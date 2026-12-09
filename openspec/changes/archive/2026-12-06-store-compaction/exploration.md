# store-compaction — Exploración

| Objetivo | Tamaño | Depende de | Estado |
|---|---|---|---|
| transversal (el store sano a largo plazo, objetivos 1 y 3) | L: reescribe filas guardadas de `memory_vectors` y del índice de docs, aunque no cambie su contenido | el paso 0, abajo; se coordina con [read-connections](../2026-12-08-read-connections/exploration.md) (57) y con [docs-index-footprint](../2026-12-06-docs-index-footprint/exploration.md) (148) | exploración (borrador) |

**Tesis:** el archivo `memory.db` crece aunque lo guardado no crezca, porque una tabla `vec0` de sqlite-vec 0.1.9 nunca reutiliza el lugar de un vector borrado salvo en su último bloque, y el índice de docs borra y reinserta pasajes cada vez que un archivo cambia. El cambio agrega al mantenimiento diario una compactación que se dispara sólo cuando una tabla `vec0` usa menos de la mitad de su capacidad: reinserta los vectores vivos con su mismo `rowid`, y con eso los bloques viejos se liberan y sus páginas vuelven a la lista libre de SQLite, que las reutiliza. No cambia ningún resultado de búsqueda. Devolver al disco lo que ya se acumuló es una decisión aparte (abajo), porque necesita un `VACUUM`.

**De dónde sale.** De una investigación previa sobre el crecimiento del directorio del perfil (unos 1 GB en `prod`), que no está en el repositorio. Midió con el esquema de las 32 migraciones y sqlite-vec 0.1.9 compilado desde el crate, sin ver el directorio real. Sus hallazgos se contrastaron con `develop` en `664ee1e`; este cambio toma su H1. H2, H3 y H5 van a [docs-index-footprint](../2026-12-06-docs-index-footprint/exploration.md), H4 a [snapshot-footprint](../../snapshot-footprint/exploration.md), H6 a [vector-int8](../../vector-int8/exploration.md), y H7, H8 y H9, con una alternativa cada uno, a [storage-extras](../../storage-extras/exploration.md). El orden y la meta (2 GB a fines de 2029) están en el [ROADMAP](../../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029).

## Paso 0 (local, común a los cambios de almacenamiento)

La investigación no vio el directorio real, y una cifra suya no cierra: 1 GB en 249 días son unos 4 MB por día, no los 17 a 20 que se citan, y unos 490 MB de ese GB son el modelo (`models/`), que no crece. Ningún cambio de almacenamiento pasa a plan sin estos números, que se leen sobre `prod` sin escribirlo y sobre una copia de su base:

1. El tamaño de cada parte del directorio: `models/`, `memory.db`, `memory.db-wal`, `backups/` (cada archivo, con su motivo en el nombre), `metrics.db` y `logs/`.
2. La curva de cada archivo desde que hay métricas: el daemon ya registra `db.file_bytes` con `file` = `db`, `wal` y `backups` (`crates/clawg-cli/src/daemon/store_probe.rs:75`), que `clawg metrics report --metric db.file_bytes` muestra por día.
3. Sobre una copia (`clawg backup` y abrir ese archivo con `sqlite3`), el peso de cada tabla: `SELECT name, sum(pgsize) FROM dbstat GROUP BY name ORDER BY 2 DESC`. Las tablas internas de `vec0` son tablas comunes y no hace falta cargar la extensión.
4. La ocupación de cada `vec0`: `SELECT count(*) FROM <t>_rowids` contra `SELECT count(*) * 1024 FROM <t>_chunks`, para `memory_vectors` y `project_doc_vectors`, y `SELECT count(DISTINCT project_id) FROM project_doc_chunk`.

Qué decide cada número: la ocupación de `project_doc_vectors` y `memory_vectors` abre este cambio (umbral: alguna por debajo del 50 %); la cantidad de raíces y el peso de `project_doc_fts` abren [docs-index-footprint](../2026-12-06-docs-index-footprint/exploration.md); la proyección a fines de 2029 (cómo se calcula está en el [ROADMAP](../../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029)) decide, después de cada etapa, si abren [snapshot-footprint](../../snapshot-footprint/exploration.md) y [vector-int8](../../vector-int8/exploration.md); el número de filas `superseded`, el peso de `memory` con sus índices y el de `logs/` deciden cada parte de [storage-extras](../../storage-extras/exploration.md).

### Resultado (2026-12-06, `prod` con clawg 0.98.1)

Leído sin escribir `prod`: la copia se hizo con `sqlite3` en modo de sólo lectura (`.backup` sobre `file:...memory.db?mode=ro`) fuera del directorio, en lugar de `clawg backup`, que deja un snapshot más en `backups/`. Los snapshots viejos se abrieron con `immutable=1`.

**El directorio pesa 6,13 GiB, no 1 GB.** La cifra de la investigación era la de `memory.db` sola.

| Parte | Tamaño | Nota |
|---|---|---|
| `backups/` | 4,62 GiB | 5 `manual` (1,10 GiB, nunca se podan) y 9 automáticos (3,52 GiB): un `pre-migration`, un `pre-undo`, un `pre-import`, un `pre-reembed` y cinco `pre-move` escritos en 8 segundos el 2026-11-08 |
| `memory.db` | 973 MiB | 27 MiB en la lista libre |
| `models/` | 465 MiB | no crece |
| `metrics.db` | 53 MiB | |
| `review/` | 35 MiB | |
| `memory.db-wal` | 18 MiB | |
| `logs/` | 0,6 MiB | |

**La curva** (`db.file_bytes`, máximo por día). `memory.db` pasó de 432 MiB el 2026-11-06 a 973 MiB el 2026-12-06: 18 MiB por día en 30 días. En ese tiempo se indexó por primera vez la documentación de 15 de los 19 proyectos, así que una parte es de una sola vez. En los últimos 7 días, con dos raíces chicas nuevas, el ritmo fue 7 MiB por día. `backups/` saltó de 1,0 a 4,6 GiB entre el 2026-11-03 y el 2026-11-08 y no cambió después.

**El peso de cada tabla.** El índice de docs es el 75 % de la base:

| Tabla | MiB |
|---|---|
| `project_doc_vectors_vector_chunks00` | 407 |
| `project_doc_chunk` | 135 |
| `memory_vectors_vector_chunks00` | 129 |
| `project_doc_fts_content` | 126 |
| `project_doc_fts_data` | 45 |
| `memory` | 39 |
| el resto (índices, `memory_fts`, piezas) | 92 |

**La ocupación de cada `vec0`:**

| Tabla | Vivos | Capacidad | Ocupación | Huecos fuera del último bloque de cada partición | Recuperable |
|---|---|---|---|---|---|
| `project_doc_vectors` (19 particiones) | 107.528 | 277.504 | 39 % | 156.462 como mínimo | unos 229 MiB |
| `memory_vectors` | 61.936 | 88.064 | 70 % | unos 25.100 | unos 37 MiB |

Los huecos de `project_doc_vectors` siguen creciendo: el snapshot del 2026-11-08 tenía 32.317 vivos en 128.000 lugares, y en 28 días los lugares crecieron 149.500 para 75.200 vivos nuevos. Los de `memory_vectors` aparecieron de golpe el 2026-11-08 (56.285 vivos en 56.320 lugares el 2026-11-04; 57.520 en 83.968 el 2026-11-08), con la importación, su deshacer y los movimientos de ese día, y desde entonces casi no crecen.

**Docs:** 19 raíces indexadas, 107.528 pasajes con 88 MiB de texto, y el texto otra vez en `project_doc_fts_content`. Dos de las 19 carpetas ya no existen, con el 9 % de los pasajes.

**`storage-extras`:** 1.262 filas `superseded` de 61.973 (2 %), `memory` con sus índices es menos de 100 MiB, y `logs/` pesa 0,6 MiB.

**Compresión de snapshots,** de muestra: uno `manual` de 55 MiB quedó en el 30 % y uno `pre-move` de 478 MiB en el 34 %.

**La proyección a fines de 2029** (1.121 días, con la fórmula del ROADMAP): 6,1 GiB + 18 MiB × 1.121 = unos 25,8 GiB con el ritmo de 30 días, y unos 13,9 GiB con el de 7 días. La fórmula no cuenta que cada snapshot automático nuevo copia la base del tamaño que tenga en ese momento, y se conservan hasta 5 más el último de cada motivo.

**Qué decide:**

- **Este cambio abre:** `project_doc_vectors` está debajo del 50 %, y sus huecos son lo que crece todos los días.
- **[docs-index-footprint](../2026-12-06-docs-index-footprint/exploration.md) abre, parte A:** 19 raíces y 126 MiB de texto copiado en el FTS. La parte B pesa el 9 % de los pasajes y se decide después de A.
- **[storage-extras](../../storage-extras/exploration.md) no abre ninguna parte:** las tres quedan lejos de sus puertas.
- **La meta de 2 GB no se alcanza con estas etapas mientras se conserven los snapshots de hoy.** Sólo los `manual` (1,10 GiB) y el modelo (0,45 GiB) ya suman 1,55 GiB. [snapshot-footprint](../../snapshot-footprint/exploration.md) deja de ser condicional: los snapshots son tres cuartos del directorio. Si la meta se mantiene, se cambia o se deja que algunos snapshots salgan, lo decide la persona antes de que abra la etapa 3.

## Premisas de la investigación, verificadas contra `develop`

| Premisa | Resultado |
|---|---|
| sqlite-vec es 0.1.9 y SQLite es 3.54.1 | **Cierta.** `sqlite-vec = "0.1"` (`Cargo.toml:42`) resuelve a 0.1.9 en `Cargo.lock`; `rusqlite` 0.42 con `bundled` (`Cargo.toml:35`) trae `libsqlite3-sys` 0.40.0, cuyo `sqlite3.c` define `SQLITE_VERSION` "3.54.1" |
| Un `INSERT` en `vec0` busca lugar sólo en el último bloque, y un bloque se libera sólo cuando queda vacío | **Cierta** en el código del crate: `vec0Update_InsertNextAvailableStep` pide `vec0_get_latest_chunk_rowid` y, si ese bloque está lleno, crea uno nuevo (`sqlite-vec.c:7882-7950`); `vec0Update_Delete_DeleteChunkIfEmpty` (`:8721`, llamado en `:9042`) borra un bloque sólo vacío. Un hueco en un bloque que no es el último no se vuelve a usar |
| `VACUUM` no recupera ese hueco | **Cierta:** el hueco está dentro de un BLOB de bloque ya reservado (`vec0_new_chunk` lo crea con `zeroblob`, `sqlite-vec.c:4518-4562`), no en una página libre |
| El índice de docs borra y reinserta todos los pasajes de un archivo que cambió | **Cierta.** `replace_doc` llama a `delete_doc` y reinserta cada pasaje con un `id` nuevo (`crates/clawg-core/src/memory/project_docs/mod.rs:1117-1148`, `delete_doc` en `:1184-1195`), y el `id` es `AUTOINCREMENT` (`crates/clawg-core/migrations/V12__project_docs.sql:23`), así que nunca cae en un hueco viejo. Un archivo sin cambios no se reescribe: el refresco compara su hash (`fingerprints`, `mod.rs:1090`). Una búsqueda sobre un índice de más de 60 s lanza un refresco (`REFRESH_INTERVAL`, `mod.rs:34`), así que cada día de trabajo sobre un repositorio deja huecos |
| Con `PARTITION KEY` el hueco es por partición | **Cierta:** `vec0_get_latest_chunk_rowid` busca el último bloque con la clave de la partición (`sqlite-vec.c:4206`), y `project_doc_vectors` está particionada por `project_id` (`V12__project_docs.sql:36-39`). Cada raíz acumula sus propios huecos |
| El re-embebido deja huecos en `memory_vectors` | **Falsa.** `write_reembed_batch` hace `UPDATE ... SET embedding` sobre el mismo `rowid` (`crates/clawg-core/src/memory/upkeep/maintenance.rs:640-646`), que sobrescribe en su lugar |
| `memory_vectors` acumula huecos | **Cierta, pero sólo por borrados.** Un borrado quita el vector en línea (`DELETE_VEC_MEMORY`, `crates/clawg-core/src/memory/upkeep/admin.rs:226`), igual que `purge` (`upkeep/secrets.rs:245`), el borrado de un proyecto (`projects/project_delete.rs:504`, `:842`), deshacer un import (`portability/undo.rs:1064`) y el barrido de vectores de filas borradas (`maintenance.rs:219-240`). Una revisión deja la versión vieja `superseded` con su vector, así que no deja hueco. El peso de esto depende de cuánto se borre, que mide el paso 0 |
| No hay `VACUUM` ni `optimize` periódicos | **Cierta.** El mantenimiento (`run_maintenance_once_at`, `maintenance.rs:72-135`) degrada tiers, barre vectores huérfanos, libera disputas, revive revisiones, poda pares y clasifica idiomas; nada más. El único `VACUUM` es el de `purge` (`leave_no_old_copy`, `secrets.rs:448-455`), que también corre `optimize` sobre los dos FTS (`:372-374`). `auto_vacuum` no se fija en ninguna apertura (`crates/clawg-core/src/memory/store/db.rs:207-231`) |
| La compactación devuelve las páginas al disco | **Sólo con un `VACUUM`.** Liberar un bloque pasa sus páginas a la lista libre, que el próximo `INSERT` reutiliza: el archivo deja de crecer, pero no se achica. Lo que ya está acumulado vuelve al disco sólo con `VACUUM` o con `auto_vacuum=INCREMENTAL`, que en una base existente exige un `VACUUM` completo una vez |
| Renombrar una tabla `vec0` sirve para reconstruirla | **No en 0.1.9:** el módulo no implementa `xRename` (`sqlite-vec.c:9386`, con el comentario del issue 43). La reconstrucción se hace sobre la misma tabla: copiar `rowid` y vector a una tabla común, borrar, reinsertar |

## Enfoques

**A. Compactar en el mantenimiento, con disparo por ocupación (recomendado).** Un paso nuevo de `run_maintenance_once_at` lee, por tabla `vec0` y por partición, los vivos (`<t>_rowids`) y la capacidad (`<t>_chunks` × 1.024). Si los vivos son menos de la mitad, copia esa tabla (o esa partición) a una tabla temporal, la borra y la reinserta con los mismos `rowid`, en una transacción. Después corre `optimize` sobre `memory_fts` y `project_doc_fts`, como ya hace `purge`. La decisión de cuándo compactar es una función pura de dos números, que se prueba sin base.

- La reconstrucción ocupa la conexión única del daemon mientras dura (la investigación midió 1,6 s con 12.500 vectores y 4,7 s con 250.000). Por partición, el índice de docs se compacta de a una raíz por vez. `memory_vectors`, que no tiene partición, se puede compactar por tandas en orden de `rowid`: borrar los vivos de los bloques más viejos y reinsertarlos al final libera esos bloques de a uno, sin una transacción larga. Cuál de las dos se usa lo decide el plan con el tamaño real del paso 0.
- Es el lugar donde ya corre el barrido de vectores, cada 24 h y fuera del camino de una búsqueda.

**B. No dejar huecos en el índice de docs.** `replace_doc` reutilizaría la fila de un pasaje cuyo texto no cambió (un `UPDATE` en lugar de borrar e insertar) y sólo borraría lo que desapareció. Baja los huecos pero no los elimina: un pasaje nuevo o quitado sigue dejando uno, y `memory_vectors` queda igual. Es complementario de A y no lo reemplaza; se evalúa en el plan sólo si A no alcanza.

**C. Un comando fuera de línea (`clawg compact`) con el daemon detenido.** Sin carrera con el tráfico, y puede terminar con `VACUUM`. Pero alguien tiene que acordarse de correrlo, y el crecimiento vuelve. Sirve para la recuperación de una vez (abajo), no como arreglo.

## Decisiones abiertas para el plan

1. **Devolver lo acumulado al disco.** A frena el crecimiento pero no achica el archivo. Las opciones: (a) un `VACUUM` dentro del daemon después de una compactación grande, que bloquea la conexión el tiempo de copiar toda la base y necesita espacio libre del tamaño de `memory.db`; (b) pasar a `auto_vacuum=INCREMENTAL` con un `VACUUM` único en una migración y después `incremental_vacuum` por tandas en el mantenimiento; (c) dejarlo a C, a mano y con el daemon detenido. La recomendación inicial es (c) para la vez única y nada después, porque A ya hace que las páginas libres se reutilicen; (b) sólo si el paso 0 muestra que la base vuelve a crecer después de compactar.
2. **El umbral.** 50 % es el de la investigación, no medido. Con bloques de 1.024 y una raíz chica, la ocupación es baja sin huecos (ver el piso de [docs-index-footprint](../2026-12-06-docs-index-footprint/exploration.md)), así que el disparo cuenta huecos (capacidad menos vivos, en bloques que no son el último), no la ocupación cruda, o espera a que 148 baje el tamaño de bloque.
3. **El orden con 148.** Si 148 va primero, su migración ya reconstruye `project_doc_vectors` y deja ese índice compacto una vez; este cambio lo mantiene. Si va este primero, la rutina de reconstrucción que escribe es la que 148 reutiliza.

## Riesgos

- **La base del usuario.** La compactación reescribe vectores guardados. Corre en una transacción, así que un corte la deshace, y conserva cada `rowid`. Lleva el test que exige `config.yaml`: sembrar una base con huecos, compactar y comprobar que cada fila viva conserva su vector byte a byte y que una búsqueda devuelve lo mismo que antes.
- **El tráfico.** Mientras compacta, un guardado, una búsqueda o un hook esperan (57 describe la cola única). Por eso el disparo es raro y por tandas.
- **El FTS.** `optimize` sobre `memory_fts` reescribe el índice entero; con un store grande también tarda. La investigación midió que, sobre el índice de docs, `optimize` recupera unos 15 MB de 139; sobre `memory_fts`, que es de contenido externo y recibe pocos borrados, se espera menos. Se mide antes de incluirlo.

## Medición

Antes y después de compactar una copia de la base real (paso 0): el tamaño de cada tabla `vec0` y de cada FTS, y que una búsqueda de memorias y una de docs devuelvan los mismos ids en el mismo orden. No toca ranking, así que no pide `rag-eval`; la igualdad de resultados la prueba un test.
