# docs-index-footprint — Exploración

| Objetivo | Tamaño | Depende de | Estado |
|---|---|---|---|
| 3 (indexar proyectos), sin cambiar lo que devuelve una búsqueda | L para la parte A (una migración que reconstruye dos tablas del índice); M para la parte B (cambia un escenario de [`specs/project-docs`](../../specs/project-docs/spec.md)) | el paso 0 de [store-compaction](../archive/2026-12-06-store-compaction/exploration.md) (147); se coordina con 147 por la rutina que reconstruye una `vec0` | exploración (borrador) |

**Tesis:** el índice de docs paga dos costos que no compran nada. Cada raíz indexada reserva un bloque entero de 1.024 vectores aunque tenga un solo `README.md` (unos 1,5 MB), y `project_doc_fts` guarda una segunda copia del texto que ya está en `project_doc_chunk`, aunque la búsqueda sólo lee su `rowid`. La parte A los saca con una migración que reconstruye las dos tablas desde lo que ya está guardado, sin volver a pasar el modelo ni leer el disco. La parte B, con puerta, saca del índice las raíces cuya carpeta ya no existe. Ninguna de las dos cambia un resultado de búsqueda.

**De dónde sale.** De los hallazgos H2, H3 y H5 de la investigación sobre el crecimiento del almacenamiento que describe [store-compaction](../archive/2026-12-06-store-compaction/exploration.md). Los tres son del índice de docs, que es derivado del disco (`crates/clawg-core/migrations/V12__project_docs.sql:3-5`), así que se juntan en un cambio: una sola migración reconstruye las dos tablas, y B se mide después de A, porque A baja el costo de cada raíz muerta.

## Premisas de la investigación, verificadas contra `develop`

| Premisa | Resultado |
|---|---|
| H2: con `PARTITION KEY`, `vec0` reserva un bloque entero por valor de la clave | **Cierta.** `project_doc_vectors` declara `project_id TEXT PARTITION KEY` (`V12__project_docs.sql:36-39`); `vec0_new_chunk` crea cada bloque con `zeroblob` del tamaño de `chunk_size` vectores (`sqlite-vec.c:4518-4562` de 0.1.9) y la inserción busca el último bloque de esa partición (`:4206`). Con 1.024 vectores de 1.536 B, cada raíz cuesta al menos 1,5 MB. La investigación midió 79 MB para 50 raíces de 20 pasajes |
| H2: `chunk_size` se puede bajar por tabla | **Cierta:** es una opción de la tabla, entero positivo y múltiplo de 8 (`sqlite-vec.c:4906-4925`) |
| H2: la partición hace que el KNN recorra sólo el proyecto pedido | **Cierta, y es una decisión escrita:** el comentario de `V12__project_docs.sql:33-35` y la spec (`openspec/specs/project-docs/spec.md:36`) dicen que así un repositorio grande no desplaza a uno chico de sus propios resultados. La búsqueda filtra por `project_id = ?3` dentro del `MATCH` (`crates/clawg-core/src/memory/project_docs/mod.rs:596`) |
| H5: `project_doc_fts` guarda su propia copia de breadcrumb y cuerpo | **Cierta.** Se creó sin `content=` (`V12__project_docs.sql:45-49`; el comentario de `:41-44` lo eligió para no necesitar triggers), y `replace_doc` inserta `passage.indexed_text()` (`mod.rs:1137`), que es `breadcrumb + "\n\n" + body` (`project_docs/chunk.rs:28-30`), los mismos dos campos que guarda `project_doc_chunk` (`mod.rs:1127`) |
| H5: la búsqueda sólo lee `rowid` del FTS y filtra por `project_id` | **Cierta** (`mod.rs:604-605`); el texto de cada hit sale de `project_doc_chunk` (`mod.rs:611`). Lo único que lee la columna `text` del FTS son dos tests (`mod.rs:1968`, que comprueba que un secreto llega redactado al índice, y `mod.rs:2032`) |
| H5: el SQLite incluido soporta `contentless_delete` y `contentless_unindexed` | **Cierta.** 3.54.1 (`libsqlite3-sys` 0.40.0); `contentless_unindexed` está en su FTS5 (`sqlite3.c:247614`). Un FTS sin contenido con `contentless_delete=1` acepta `DELETE ... WHERE rowid = ?`, que es como borran `delete_doc` (`mod.rs:1190`) y la limpieza de secretos (`upkeep/secrets.rs:374` corre `optimize`, que también acepta) |
| H3: el índice de una raíz cuya carpeta desapareció nunca se borra | **Cierta y especificada:** «el refresco falla y los pasajes siguen ahí» (`openspec/specs/project-docs/spec.md:221-224`). El índice de una raíz sólo se borra al purgar el borrado de un proyecto (`drop_root_index_in`, `mod.rs:1172`, llamado en `upkeep/secrets.rs:367-368`) o al borrar un proyecto (`projects/project_delete.rs:514`) |
| H3: alcanza con mirar si la carpeta existe | **No alcanza.** Una carpeta de un disco desmontado o de red falta un rato y vuelve. Ninguna tabla guarda desde cuándo falta una raíz: `project_path` no tiene una columna de última vez vista (`crates/clawg-core/migrations/V27__project_registry.sql`). B necesita guardar ese dato o decidir sin él |

## Parte A: la migración (recomendada)

Una migración `V33` que, en su transacción:

1. Copia `rowid`, `project_id` y vector de `project_doc_vectors` a una tabla común, borra la `vec0` y la vuelve a crear con un `chunk_size` chico, y reinserta. `vec0` 0.1.9 no implementa `xRename` (`sqlite-vec.c:9386`), así que no se puede crear con otro nombre y renombrar. De paso deja el índice sin huecos (H1 de 147).
2. Borra `project_doc_fts` y la crea sin contenido: `fts5(text, project_id UNINDEXED, content='', contentless_delete=1, contentless_unindexed=1, tokenize='unicode61 remove_diacritics 2')`, y la llena desde `project_doc_chunk` con el mismo texto que escribe `indexed_text`. Mismos tokens, mismo BM25.

Nada se re-embebe y no se lee el disco. La migración ya deja antes el snapshot `pre-migration` (`crates/clawg-core/src/memory/store/db.rs:232-240`), y el índice entero se puede rehacer desde el disco si hiciera falta, así que la vuelta atrás es la de cualquier migración.

**Decisión sobre la partición.** Tres caminos:

- **(a) Mantener la partición con un `chunk_size` chico (recomendado).** El KNN sigue recorriendo sólo la raíz pedida y no cambia ningún resultado: la búsqueda es exacta y el tamaño de bloque no entra en la distancia. El costo es recorrer más bloques en un repositorio grande (12.500 pasajes son 13 bloques de 1.024 o 196 de 64). El plan fija el valor (64, 128 o 256) midiendo la búsqueda de docs sobre un índice grande antes y después, con el umbral escrito antes de medir.
- **(b) Quitar la partición y filtrar por una columna de metadata.** Sin piso por raíz, pero cada búsqueda recorre los vectores de todas las raíces. Va contra la decisión escrita de V12 y la spec. Se descarta salvo que (a) no alcance el umbral de latencia.
- **(c) No tocarla.** El piso queda en 1,5 MB por raíz. Vale si el paso 0 muestra pocas raíces.

**Lo que se descarta de H5.** `detail=column` bajaría otro 30 % del FTS según la investigación, pero pierde las posiciones, y la búsqueda arma frases (cada token va entre comillas y uno con `_`, como `user_id`, el tokenizador lo parte en una frase de dos términos; `fts_match_expression`, `crates/clawg-core/src/memory/retrieval/search.rs:649-656`). Cambiaría resultados, así que queda fuera.

**Qué cambia para los tests.** Los dos tests que leen `text` del FTS (`mod.rs:1968`, `:2032`) pasan a comprobar lo mismo sin leer el contenido: que el secreto redactado no se encuentra con un `MATCH` y que el pasaje sí, y el volcado compara contra `indexed_text` de la fila de `project_doc_chunk`. La spec cambia la frase «`project_doc_fts` guarda su propio texto» (`specs/project-docs/spec.md:36`).

## Parte B: raíces que ya no existen (con puerta)

**Sube sólo si**, con A aplicada, el paso 0 muestra que las raíces cuya carpeta falta pesan algo que importe frente al resto del índice. Con A, una raíz muerta cuesta sus pasajes y nada más, así que es probable que se cierre sin código.

Si sube: el mantenimiento anota cuándo vio por primera vez que la carpeta de una raíz con `index_docs` falta, la borra cuando la falta lleva más de un plazo (la investigación propone 30 días, sin medir), y borra la anotación si la carpeta vuelve. El índice se reconstruye solo al volver la carpeta, porque es derivado. Cambia el escenario «raíz que ya no existe» de la spec. Guardar la anotación es un dato nuevo (una columna o una tabla), con su test de migración.

## Fuera de alcance

- Las memorias, `memory_vectors` y `memory_fts`.
- Cuantizar los vectores de docs: va con [vector-int8](../vector-int8/exploration.md).
- Cambiar qué se indexa (tipos de archivo, tope de 2.000 archivos por raíz).

## Medición

- Tamaño de `project_doc_vectors` y `project_doc_fts` antes y después de la migración, sobre una copia de la base real (paso 0).
- Que una búsqueda de docs devuelva los mismos pasajes en el mismo orden antes y después, sobre un índice sembrado: un test.
- La latencia de la búsqueda de docs con cada `chunk_size` candidato, con el umbral fijado en el plan antes de medir.
