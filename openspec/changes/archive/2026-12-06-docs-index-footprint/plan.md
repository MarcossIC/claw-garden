# docs-index-footprint — Plan

Corre en: nube (se prueba con el embedder falso y bases sembradas); la medición sobre una copia de `prod` es local · Necesita a la persona: para aprobar este plan y para la medición sobre la copia de `prod`

Cubre la parte A de la [exploración](exploration.md). La parte B (raíces cuya carpeta falta) sigue con su puerta: se mide después de publicar esta.

## Problema

El índice de docs guarda dos cosas que ninguna búsqueda usa. El [paso 0](../2026-12-06-store-compaction/exploration.md) lo midió en `prod` el 2026-12-06: 19 raíces, 107.528 pasajes con 88 MiB de texto, y otros 126 MiB en `project_doc_fts_content`.

- **El texto está dos veces.** `project_doc_fts` se creó con su propio contenido (`crates/clawg-core/migrations/V12__project_docs.sql:45-49`). `replace_doc` le escribe `passage.indexed_text()` (`crates/clawg-core/src/memory/project_docs/mod.rs:1136-1139`), que es `breadcrumb + "\n\n" + body` (`crates/clawg-core/src/memory/project_docs/chunk.rs:28-30`), los mismos dos campos que guarda `project_doc_chunk` (`mod.rs:1127-1130`). La búsqueda lee del FTS sólo el `rowid` y filtra por `project_id` (`mod.rs:603-606`); el texto de cada resultado sale de `project_doc_chunk` (`mod.rs:611`). Lo único que lee la columna `text` del FTS son dos tests (`mod.rs:1968` y `:2032`).
- **Cada raíz reserva bloques de 1.024 vectores.** `project_doc_vectors` está particionada por `project_id` (`V12__project_docs.sql:36-39`) y no declara `chunk_size`, así que sqlite-vec 0.1.9 usa 1.024 (`sqlite-vec.c:4942-4943`). Cada bloque nace entero con `zeroblob` (`sqlite-vec.c:4518-4562`), y una partición sólo inserta en su último bloque (`sqlite-vec.c:4206`). Una raíz con un solo `README.md` ocupa 1,5 MB, y cada partición deja en promedio medio bloque vacío. En la copia de `prod` compactada quedaron 117 bloques para 107.528 pasajes: 12.280 lugares vacíos, unos 18 MiB.

## Objetivo y fuera de alcance

Sirve al objetivo 3 y a la meta de almacenamiento del [ROADMAP](../../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029): sacar del índice de docs lo que crece sin que crezca lo indexado, sin cambiar un resultado de búsqueda salvo entre pasajes a la misma distancia exacta (decisión 1). Lo esperado en `prod` son unos 120 MiB del FTS y unos 17 MiB de los vectores, y que cada raíz nueva deje de costar 1,5 MB.

Fuera de alcance:

- **La parte B**, las raíces cuya carpeta ya no existe.
- **`detail=column` en el FTS:** pierde las posiciones, y la búsqueda arma frases (`fts_match_expression`, `crates/clawg-core/src/memory/retrieval/search.rs:649-656`). Cambiaría resultados.
- **Quitar la partición de `project_doc_vectors`:** la exploración lo descarta, porque va contra lo que dicen `V12__project_docs.sql:33-35` y la spec.
- Las memorias, `memory_vectors`, `memory_fts` y los vectores int8 ([vector-int8](../../vector-int8/exploration.md)).
- Qué se indexa, cómo se trocea, el ranking y el contrato MCP.
- El código de producción del índice: `replace_doc`, `delete_doc`, `search` y la compactación quedan como están. Lo que cambia son dos migraciones y los tests.

## Hecho

La migración del FTS (`V33`), sobre una base sembrada en V32 con memorias y dos raíces indexadas, una de 3 pasajes y otra con más pasajes que un bloque:

- H1. Dada la base en V32, cuando se abre con esta versión, entonces cada fila de `project_doc_chunk`, `project_doc_file` y `memory` MUST quedar igual → `db::tests::the_docs_index_keeps_every_passage_when_its_text_index_drops_its_copy`
- H2. Dada la base migrada, entonces ningún valor de `project_doc_fts_content` MUST contener el texto de un pasaje, y `SELECT text FROM project_doc_fts` MUST devolver `NULL` → `db::tests::the_docs_text_index_keeps_no_copy_of_the_text`
- H3. Dadas cinco consultas léxicas, entonces la lista de `rowid` y el `rank` de BM25 de cada una MUST ser iguales antes y después de migrar, con el filtro de `project_id` → `db::tests::the_docs_text_index_finds_the_same_after_dropping_its_copy`
- H4. Dado un pasaje reindexado después de migrar (`replace_doc`), entonces una palabra que sólo estaba en el texto viejo MUST NOT encontrarse, y una del texto nuevo MUST encontrarse → `project_docs::tests::a_reindexed_doc_leaves_no_old_word_in_the_text_index`
- H4b. Dado un doc borrado después de migrar, porque su archivo ya no está (`delete_doc`) o porque se vacía su raíz (`drop_root_index_in`), entonces una palabra que sólo estaba en él MUST NOT encontrarse → `project_docs::tests::a_deleted_doc_leaves_no_word_in_the_text_index`

Los dos protegen `contentless_delete=1`: sin esa opción, el `DELETE` de `delete_doc` falla, y `replace_doc` lo llama antes de reinsertar.

La migración de los vectores (`V34`), sobre la misma base:

- H5. Dada la base en V32, cuando se abre, entonces cada `rowid` de `project_doc_vectors` MUST conservar su vector byte a byte y su partición → `db::tests::every_docs_vector_keeps_its_bytes_and_its_project_through_the_new_chunk_size`
- H6. Dada la base migrada, entonces cada bloque de `project_doc_vectors_chunks` MUST tener tamaño N (el valor que fija la medición) y cada partición MUST tener ⌈vivos / N⌉ bloques → `db::tests::the_docs_vectors_take_chunks_of_the_new_size`
- H7. Dadas cinco consultas por vector, sobre vectores sin empates de distancia, entonces la lista de `rowid` y la distancia de cada uno MUST ser iguales antes y después de migrar, con el filtro de partición. Entre filas a la misma distancia exacta, el orden y cuál entra en el corte de `k` pueden cambiar (decisión 1) → `db::tests::the_docs_vectors_find_the_same_with_the_new_chunk_size`

Las dos juntas:

- H8. Dada una base nueva, cuando se abre, entonces la definición de `project_doc_fts` y la de `project_doc_vectors` en `sqlite_master` MUST ser las mismas que en una base migrada desde V32 → `db::tests::a_new_store_and_a_migrated_one_build_the_docs_index_alike`
- H9. Dadas V33 y V34, entonces su checksum MUST quedar fijado → la fila de cada una en `migrations::tests::published_migration_checksums_are_pinned`
- H10. Dado `a_secret_in_a_doc_never_reaches_the_index`, entonces MUST comprobar lo mismo sin leer el texto del FTS: el token no se encuentra con `MATCH` y el pasaje con `[REDACTED:github_token]` sí. `dump` (`mod.rs:2025-2048`) MUST comparar contra `indexed_text` de la fila de `project_doc_chunk` → los dos tests, en `project_docs/mod.rs`
- H11. Dados los tests de la compactación que asumen bloques de 1.024 en `project_doc_vectors` (en `compaction.rs`, `a_compacted_partition_holds_no_more_chunks_than_it_needs`, `a_partition_without_holes_is_left_as_it_is`, `compact_gives_the_holes_back_to_the_disk` y `a_table_whose_chunks_lost_their_rowids_is_left_alone`; en `maintenance.rs`, `a_pass_compacts_the_vector_tables`), entonces MUST comprobar lo mismo con el tamaño que lee de `project_doc_vectors_chunks`: los bloques de antes y de después y las filas que se mueven salen de ese tamaño, sin bajar ninguna cota. El que comprueba que una partición sin huecos suficientes no se mueve MUST borrar menos lugares que un bloque de ese tamaño, porque con bloques más chicos los 300 de antes ya suman más de uno → los mismos tests

Lo que no cambia:

- Nada fuera de `crates/clawg-core/migrations/V33__*.sql` y `V34__*.sql`, `crates/clawg-core/src/memory/store/migrations.rs` (el `touch` que obliga a recompilar, `migrations.rs:14-19`, y los checksums), los tests de `crates/clawg-core/src/memory/store/db.rs`, `crates/clawg-core/src/memory/project_docs/mod.rs`, `crates/clawg-core/src/memory/upkeep/compaction.rs` y `maintenance.rs`, `openspec/specs/project-docs/spec.md` y `openspec/specs/storage/spec.md`.
- No se afloja ni se borra ningún test existente. H10 y H11 cambian cómo comprueban, no qué comprueban.

## Medición

Antes de escribir V34, en la nube, con el binario de test y sin tocar ningún perfil:

- **El tamaño de bloque.** Sobre una base sembrada como `prod`: 19 particiones con 107.528 pasajes, la más grande de 25.000 (en `prod`, 24.831). Se corren 200 búsquedas por vector con `k = 50` (`CANDIDATES_PER_CHANNEL`, `mod.rs:39`) sobre la partición más grande y se toma el p95, con N = 1.024, la referencia, y con los candidatos 256, 128 y 64. **Umbral, fijado antes de medir:** el p95 de un candidato MUST NOT pasar 1,25 veces el de 1.024. Se elige el candidato más chico que lo cumple. Si ninguno de los tres lo cumple, V34 no se escribe y el cambio queda en V33 (la decisión 1 dice por qué alcanza).
- **El tiempo de la migración.** Sobre esa misma base en V32, con 88 MiB de texto, V33 y V34 juntas MUST tardar menos de 20 s con el binario de debug.

La medición es de una sola vez y no se commitea. El método, los números y el N elegido van en el Registro.

Antes de archivar, en local, sobre una copia de `prod` hecha con `sqlite3 ... ".backup"` desde `?mode=ro`, nunca sobre `prod`, con el binario de debug y `CLAWG_TEST_HOME` apuntando a la copia:

- **El primer arranque** (snapshot `pre-migration`, V33, V34 y, si la copia sigue en `auto_vacuum = NONE`, la conversión) MUST terminar dentro de los 60 s que el bridge espera a un daemon (`AUTOSTART_TIMEOUT`, `crates/clawg-cli/src/client.rs:52`). Si no termina, se para y se le presenta a la persona antes de seguir.
- **El tamaño:** después de la primera pasada de mantenimiento, `memory.db` MUST bajar al menos 100 MiB respecto de la misma copia abierta con 0.104.0. Lo esperado son unos 135 MiB.
- **Las búsquedas:** 10 búsquedas de docs elegidas antes de migrar MUST devolver los mismos pasajes en el mismo orden, con puntajes iguales hasta 6 decimales, salvo donde el canal por vector tenga pasajes a la misma distancia exacta: ahí se anota qué cambió y se comprueba que los pasajes que cambiaron estaban empatados. Se eligen sobre raíces cuya carpeta no existe, para que un refresco no reindexe a mitad, como en la medición de [store-compaction](../2026-12-06-store-compaction/plan.md#verificación).

No cambia el ranking: las dos listas que se fusionan son las mismas (H3 y H7), salvo el orden entre empates exactos de distancia. Por eso no pide `rag-eval --docs`.

## Decisión

**1. Se mantiene la partición, con bloques más chicos.** El KNN sigue recorriendo sólo la raíz pedida. La búsqueda es exacta y el tamaño del bloque no entra en la distancia, así que ningún resultado cambia salvo entre pasajes a la misma distancia exacta: sqlite-vec recorre los bloques en orden y en un empate gana la fila del bloque anterior, y V34 reinserta por `project_id` y `rowid`, así que entre empatados el orden y cuál entra en el corte de `k` pueden cambiar. Como `fuse` puntúa cada pasaje por su posición en la lista, ese cambio mueve también su puntaje fusionado. Es la regla que SC2 de [`specs/storage`](../../../specs/storage/spec.md) ya tiene para la compactación; conservar el orden de los empates pediría reinsertar en el orden de bloques de antes, que la compactación diaria tampoco conserva. El costo es recorrer más bloques en una raíz grande: 25.000 pasajes son 25 bloques de 1.024 o 196 de 128. Lo decide la medición.

| Alternativa | Por qué no |
|---|---|
| Quitar la partición y filtrar por una columna | Cada búsqueda recorre los vectores de todas las raíces, y un repositorio grande puede sacar a uno chico de sus propios resultados (`V12__project_docs.sql:33-35`) |
| No tocar los vectores (sólo V33) | Hoy son unos 17 MiB de 135, pero cada raíz nueva suma 1,5 MB para siempre. Queda como salida si la medición no encuentra un N que cumpla el umbral |

**2. El FTS pasa a no tener contenido:** `fts5(text, project_id UNINDEXED, content='', contentless_delete=1, contentless_unindexed=1, tokenize='unicode61 remove_diacritics 2')`. Mismo tokenizador, mismos tokens y mismas estadísticas de BM25, porque `%_docsize` se sigue escribiendo. `contentless_delete=1` deja borrar por `rowid`, que es lo que hacen `delete_doc` (`mod.rs:1190`) y la purga (`crates/clawg-core/src/memory/upkeep/secrets.rs:367-374`). `contentless_unindexed=1` guarda `project_id`, que el filtro de la búsqueda lee (`mod.rs:605`). El SQLite incluido es 3.54.1 (`libsqlite3-sys` 0.40.0) y soporta las dos opciones.

| Alternativa | Por qué no |
|---|---|
| Contenido externo (`content='…'`) sobre una vista de `project_doc_chunk` | El texto indexado no es una columna sino `breadcrumb + "\n\n" + body`. Un borrado tendría que pasar los valores viejos con el comando `'delete'`, y nadie lee el texto del FTS |
| Sacar `project_id` del FTS y filtrar con un `JOIN` a `project_doc_chunk` | Cambia la consulta de la búsqueda y ahorra unos pocos MiB más. Este cambio no toca código de producción |

Lo que se pierde: no se puede leer el texto desde el FTS ni reconstruirlo con `'rebuild'`. Nadie hace ninguna de las dos cosas, y el índice entero se rehace desde el disco.

**3. Dos migraciones, una por tabla.** `V33` reconstruye el FTS desde `project_doc_chunk` con el mismo texto que escribe `indexed_text`. `V34` copia `rowid`, `project_id` y vector a una tabla temporal, borra la `vec0`, la crea con `chunk_size=N` y reinserta ordenando por `project_id` y `rowid`. `vec0` no implementa `xRename` (`sqlite-vec.c:9386`), así que no se puede crear con otro nombre y renombrar. Las dos corren en la misma transacción del arranque (`configured`, `crates/clawg-core/src/memory/store/db.rs:448-459`, con `set_grouped(true)`), y ninguna vuelve a pasar el modelo ni lee el disco.

| Alternativa | Por qué no |
|---|---|
| Una sola migración | Separadas, cada una tiene su commit con sus tests, y V34 puede quedar afuera sin tocar V33 si la medición lo pide |
| Reconstruir en el mantenimiento diario, raíz por raíz | `chunk_size` es de la tabla entera y no se puede renombrar, así que no hay forma de pasar de a una partición |
| Vaciar el índice y dejar que el refresco lo rehaga | Vuelve a pasar el modelo por 107.528 pasajes: horas de CPU |

## Datos y vuelta atrás

- **Qué se reescribe:** `project_doc_fts` y `project_doc_vectors`, que derivan del disco (`V12__project_docs.sql:3-5`). Ninguna memoria, ningún `project_id` y ningún estado cambia. Cada pasaje conserva su `id`, que es el `rowid` de su vector y de su entrada léxica.
- **La prueba con datos de antes:** H1 a H8 siembran la base con `seed_on_disk(dir, Some(32))` (`db.rs:554`) y escriben el índice con las mismas sentencias de `replace_doc`.
- **Un corte a mitad:** las migraciones pendientes corren en una sola transacción. Si una falla, la base queda en V32 (`specs/storage`, «Migraciones atómicas»).
- **El espacio:** lo que se libera va a la lista libre. Una base en `INCREMENTAL` lo devuelve al disco en la pasada diaria. Una que sigue en `NONE` se convierte en ese mismo arranque, después de las migraciones, sólo si el disco tiene libre el doble de su tamaño y la reescritura termina (`room_to_convert`, `convert_to_incremental`, `crates/clawg-core/src/memory/store/db.rs`); si no, las páginas liberadas quedan en la lista libre del archivo y el próximo arranque lo intenta de nuevo. No hay ningún paso a mano.
- **Vuelta atrás:** el arranque escribe antes el snapshot `pre-migration` (`db.rs:240-249`). Una versión anterior no abre una base en V34 (`SchemaPlan::Newer`, `crates/clawg-core/src/memory/store/backup.rs:82`) y no la toca. Para volver: instalar la versión anterior y restaurar ese snapshot con `clawg restore`. El índice también se puede borrar y rehacer desde el disco.

## Pasos

1. H10: los dos tests pasan a comprobar sin leer el texto del FTS. Pasan antes y después. → `test(docs): check the docs text index by what it finds, not by the text it keeps`
2. H1 a H4 y la fila de V33 en H9 fallan. Se escribe `V33__docs_text_index_without_content.sql` y se toca `migrations.rs`. → `feat(docs): keep the docs text index without a copy of the passages`
3. La medición del tamaño de bloque y del tiempo de la migración, sin commit. N y los números van al Registro.
4. H11: los tests de la compactación leen el tamaño del bloque de la tabla. Pasan antes y después. → `test(store): size the compaction tests by the chunk size of their table`
5. H5 a H8 y la fila de V34 en H9 fallan. Se escribe `V34__docs_vector_chunk_size.sql`. → `feat(docs): give the docs vectors chunks of N rows so a small project reserves less`
6. La spec: `openspec/specs/project-docs/spec.md:36` (el FTS no guarda texto y el tamaño de bloque) y «Datos de la versión anterior» (`:638-651`, con sus tests). En `openspec/specs/storage/spec.md`, SC1 y SC2 aclaran que el tamaño del bloque es el de cada tabla. → `docs(docs): say the docs index keeps no copy of its text and takes smaller vector chunks`
7. Los cierres sobre el último commit y la revisión.
8. La medición sobre la copia de `prod` (local), anotada abajo.

## Registro

- El plan se aprobó al pedir su implementación, el 2026-12-06. Se implementa en la nube, sin acceso a `cdn.pyke.io`, de donde `ort-sys` baja ONNX Runtime al compilar: se compiló contra la 1.24.2 de la rueda de PyPI con `ORT_LIB_LOCATION` y `ORT_PREFER_DYNAMIC_LINK=1`. No cambia nada del repositorio.
- Paso 1: `dump` arma el texto indexado de la fila de `project_doc_chunk` sólo cuando el FTS tiene una fila con ese `rowid`, así que sigue comprobando que cada pasaje tiene su entrada léxica.
- Paso 2: H4 pasa también antes de V33: con contenido propio, el `DELETE` por `rowid` funciona. Protege `contentless_delete=1` (sin esa opción, el `DELETE` falla) y se vio fallar H2 sin la migración. Los tres tests que cuentan las migraciones aplicadas (`a_v8_database_opens_unchanged_under_grouped_migrations`, `idempotent_migrations_second_open` y `e2e_store_smoke`, en `db.rs`) pasan a 33 en ese commit y a 34 en el de V34; no estaban en la lista del plan.
- Paso 3, la medición del tamaño de bloque. Una base con 19 particiones que suman 108.028 vectores, la más grande de 24.831, con el binario de test de debug, en Linux con 4 núcleos; 10 búsquedas de calentamiento y 200 medidas con `k = 50` sobre la partición más grande. El ruido entre corridas es grande, así que se corrió cinco veces. Cociente del p95 contra el de 1.024, umbral 1,25:

  | N | corrida 1 | 2 | 3 | 4 | 5 |
  |---|---|---|---|---|---|
  | 256 | 1,06 | 1,16 | 1,08 | 0,90 | 0,85 |
  | 128 | 1,09 | 0,98 | 1,10 | 0,86 | 0,89 |
  | 64 | 1,03 | **1,26** | 1,18 | 1,03 | 1,02 |

  64 pasó el umbral en una corrida de cinco, así que se eligió **128**, el más chico que lo cumple en todas. En esa base el archivo pasó de 170,6 MiB con 1.024 a 162,9 MiB con 128.
- Paso 3, el tiempo de la migración. Una base en V32 con esos 108.028 pasajes y 87,9 MiB de texto: V33 y V34 juntas tardaron 17,3 s con el binario de debug (umbral 20 s). Después de la conversión a `INCREMENTAL` y un `incremental_vacuum`, el archivo bajó de 404,6 a 291,9 MiB.
- Paso 4: `a_partition_without_holes_is_left_as_it_is` borra un lugar menos que un bloque (`size - 1`) en vez de 300, que con bloques de 128 ya son más de uno. Con 1.024 borra 1.023: el caso borde, más fuerte que antes. `a_compacted_partition_holds_no_more_chunks_than_it_needs` deja de fijar los 5 bloques de antes, que dependen de cómo sqlite-vec reusa los lugares del bloque más nuevo, y pide al menos dos bloques de más; lo que fija igual que antes es el después, ⌈3.000 / tamaño⌉. `compact_gives_the_holes_back_to_the_disk` y `a_table_whose_chunks_lost_their_rowids_is_left_alone` calculan los bloques y las filas que se mueven con el tamaño leído.
- Paso 5: los vectores del test se arman con splitmix64 en [−1, 1]. Con los de `compaction.rs`, que repiten un patrón lineal, muchas distancias empatan y el orden entre empates cambió con la nueva disposición de bloques, como ya dice SC2 de [`specs/storage`](../../../specs/storage/spec.md). Con vectores sin empates, H7 compara las listas enteras con su distancia. En `prod`, dos pasajes con el mismo texto indexado tienen el mismo vector, y entre ellos el orden puede cambiar: la medición del paso 8 lo dirá si alguna de sus búsquedas lo toca.
- Paso 2: los tests de V33 y V34 abren el store con `MemoryStore::open` en el cuerpo de cada uno, sin un helper, porque `a_unit_test_closes_the_store_it_opens_on_disk` lee los tests como texto y le carga al test anterior lo que abre un helper.
- H1, H3, H5, H7 y H8 pasan también sin las migraciones: comprueban que nada cambia. Los que se vieron fallar sin ellas son H2 (sin V33) y H6 (sin V34).
- Pasos 1 a 6 hechos, con la revisión de la ronda 1 (abajo). Queda la medición sobre la copia de `prod` (paso 8), que es local.

## Verificación

**Los cierres** sobre `3404627`, en Linux (nube): `cargo test --workspace --no-fail-fast` y `cargo clippy --workspace --all-targets -- -D warnings` dieron 0. Después de los arreglos de la ronda 1 se corrieron los tests de `compaction.rs`, y los cierres otra vez sobre el último commit.

**Ronda 1 de la revisión.** Sin el CLI de Cursor en la nube, `change-reviewer` ocupó el lugar de `clawg review`. Dio WARNINGS: H1 a H11 se cumplen, ningún test se borró ni se ignoró, y las dos migraciones no pierden datos.

| Hallazgo | Qué se hizo |
|---|---|
| W1: `a_compacted_partition_holds_no_more_chunks_than_it_needs` aflojó el «antes» de `== 5` a una cota | Arreglado: `chunks_with_holes` calcula el número exacto para el tamaño del bloque (5 con 1.024, 39 con 128) |
| W2: entre vectores idénticos el orden puede cambiar, y H7 no lo permitía | Aceptado: es la regla que SC2 ya tiene para la compactación, y la spec lo dice. La medición del paso 8 lo comprueba sobre `prod` |
| W3: H8 no puede fallar, porque una base nueva corre las mismas migraciones | Aceptado: H8 es cierto por cómo se construye una base; el test queda como guarda si un día una base nueva se arma de otra forma |
| W4: `specs/storage` seguía diciendo V32 y 3 bloques en el escenario de SC2 | Arreglado: V34 y ⌈3.000 / 128⌉ = 24 bloques |
| Sugerencia: durante V34 la base tiene a la vez los bloques viejos, la copia y los nuevos, además del snapshot y el WAL | Para el paso 8: mirar el espacio libre que pide el primer arranque. Si el disco se llena, la migración vuelve atrás y la base queda en V32 |

**Una revisión externa,** después de la ronda 1, sobre este plan y sobre lo que dejó store-compaction:

| Hallazgo | Qué se hizo |
|---|---|
| Con 1.024 entre los candidatos, «si ninguno lo cumple» no podía pasar | 1.024 es la referencia y los candidatos son 256, 128 y 64. La medición ya se hizo así |
| H4 mezclaba el reindexado y el borrado | H4 y H4b, cada uno con su test: el test de antes se dividió en dos, con las mismas comprobaciones |
| H11 nombraba dos tests de los cinco que dependen del tamaño de bloque | Los nombra todos, como el Registro del paso 4 ya decía |
| H7 y la decisión 1 prometían que ningún resultado cambia, y entre empates exactos puede cambiar el orden, cuál entra en el corte de `k` y, por la posición, el puntaje de `fuse` | Se dice la excepción, la misma que SC2, y la medición del paso 8 anota los empates |
| «El espacio» prometía la conversión en el mismo arranque | Depende del espacio libre y de que la reescritura termine; si no, el próximo arranque |

**Los cierres en Windows** sobre `50d31cc0`, con `target-test`: `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings` dieron 0.

**La medición del paso 8,** el 2026-12-06, sobre una copia de `prod` (0.98.1, V32, `auto_vacuum = NONE`, 1.020,0 MB) hecha con `sqlite3 ... ".backup"` desde `?mode=ro`. Dos brazos, cada uno sobre su propia copia, con el binario de debug y `CLAWG_TEST_HOME` (se comprobó que los dos leen esa variable) y el modelo real: la línea base es el binario de `0d0f6984` (0.104.1, antes de este cambio), compilado desde un worktree, y el nuevo el de `50d31cc0`. Las 10 búsquedas se fijaron antes de migrar, sobre `rsc-brain` (6) y `txtai` (4), las dos raíces cuya carpeta no existe, con `limit = 10`.

| Qué | Umbral | Resultado |
|---|---|---|
| El primer arranque | dentro de 60 s | **114 s, no lo cumple.** El snapshot tardó 3 s, V33 y V34 juntas unos 103 s y la conversión 8 s. La línea base escuchó a los 14 s (sólo la conversión). V33 sola, con `sqlite3` 3.51 sobre otra copia, tardó 3,4 s, así que casi todo es V34. El perfil `dev` compila también el C de SQLite y sqlite-vec sin optimizar |
| `memory.db` después de la primera pasada | baja al menos 100 MiB respecto de la línea base | de 680.566.784 a 537.325.568 bytes: −136,6 MiB |
| Las 10 búsquedas de docs | los mismos pasajes en el mismo orden, puntajes hasta 6 decimales | iguales las 10, sin empates que cambiaran |

Las dos copias terminaron con 62.030 memorias, 107.699 pasajes, 10.782 archivos y el mismo largo de texto. `project_doc_vectors` pasó de 117 bloques de 1.024 (después de compactar) a 850 de 128. La primera pasada movió 55.420 filas de 236 bloques en la línea base y 2.168 de 27 en la nueva.

Lo que pasa si el primer arranque tarda más de 60 s: `clawg update` espera hasta `PREPARE_WAIT` (600 s, `crates/clawg-cli/src/update/plan.rs:184`) a un daemon que migra, así que la actualización termina. El bridge que arranca un daemon por su cuenta deja de esperarlo a los 60 s (`AUTOSTART_TIMEOUT`, `crates/clawg-cli/src/client.rs:52`): esa sesión arranca sin memoria y el daemon sigue migrando.

**El arranque con un binario optimizado.** Con el permiso de la persona, el mismo commit se compiló con `cargo build --release -p clawg-cli --features clawg-core/testing` en `target-test` (sin instalarlo, sin publicar nada y borrado después), se comprobó que lee `CLAWG_TEST_HOME` y se corrió con `--profile dev` sobre dos copias nuevas: 106 s y 112 s hasta que `/health` respondió. El tamaño de los archivos, tomado cada 4 s, muestra que la WAL crece parejo, unos 2,6 MiB/s, durante unos 95 s; después vienen el commit y la conversión, de 8 s. Optimizar el C no cambia el tiempo, así que la migración no está limitada por la CPU sino por las lecturas y escrituras de páginas. La caché de páginas es la de SQLite por defecto (2 MiB): `db.rs` no fija `cache_size`.

**El arranque, aceptado.** Se le presentaron a la persona las opciones: aceptar el arranque, acelerar V34 o dejar sólo V33. La persona aceptó los 114 s porque es un costo de una sola vez: se paga en el primer arranque de esta versión, y los siguientes arranques no migran nada. `clawg update` espera a un daemon que migra hasta 600 s. Si el bridge arranca el daemon por su cuenta en ese primer arranque, esa sesión queda sin memoria, y la siguiente lo encuentra listo.

**Pendiente en local, después de publicar:** nada a mano. El primer arranque de la versión nueva en `prod` migra y convierte la base, y la primera pasada diaria, 5 minutos después, devuelve las páginas. Se mira en `serve.log`, en la línea «memory.db now gives its free pages back» y en las de `maintenance`. La parte B (las raíces cuya carpeta falta) queda con su puerta en [ideas.md](../../../ideas.md#mejoras-propuestas): en la copia de `prod` del 2026-12-06 eran 2 raíces, `rsc-brain` y `txtai`, con el 9,2 % de los pasajes.

