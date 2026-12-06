# store-compaction — Plan

Corre en: nube o local (se prueba con el embedder falso); la medición sobre una copia de `prod` es local · Necesita a la persona: para aprobar este plan y, después de publicar, para correr `clawg compact` sobre `prod`

## Problema

`memory.db` crece aunque lo guardado no crezca. El [paso 0](exploration.md#resultado-2026-12-06-prod-con-clawg-0981) lo midió en `prod`: `project_doc_vectors` ocupa 407 MiB con el 39 % de sus lugares vivos y al menos 156.462 huecos (unos 229 MiB), y `memory_vectors` está al 70 % (unos 37 MiB de huecos).

- El índice de docs borra y reinserta todos los pasajes de un archivo que cambió (`replace_doc` → `delete_doc`, `crates/clawg-core/src/memory/project_docs/mod.rs:1117-1148` y `:1183-1195`), con un `id` nuevo de `AUTOINCREMENT` (`crates/clawg-core/migrations/V12__project_docs.sql:23`).
- sqlite-vec 0.1.9 inserta sólo en el bloque más nuevo de la partición: busca el primer lugar libre de ese bloque y, si está lleno, crea otro (`vec0Update_InsertNextAvailableStep`, `sqlite-vec.c:7882-7960`). Un hueco en un bloque anterior no se vuelve a usar. Un bloque se libera sólo cuando queda vacío, y entonces se borra de `_chunks` y de `_vector_chunks00` (`vec0Update_Delete_DeleteChunkIfEmpty`, `sqlite-vec.c:8721-8800`).
- El mantenimiento diario no compacta nada (`run_maintenance_once_at`, `crates/clawg-core/src/memory/upkeep/maintenance.rs:72-135`). El único `VACUUM` y el único `optimize` de los FTS están en `purge` (`crates/clawg-core/src/memory/upkeep/secrets.rs:372-374` y `leave_no_old_copy`, `:449-460`).
- Medido sobre una copia de `prod` el 2026-12-06: `optimize` sobre `project_doc_fts` lo baja de 45,7 a 29,8 MiB en 0,7 s, y sobre `memory_fts` de 8,5 a 8,2 MiB. `VACUUM` tarda 7,8 s sobre la copia de 1 GB y, sin compactar los vectores, recupera 58 MB.

## Objetivo y fuera de alcance

Sirve a los objetivos 1 y 3 y a la meta de almacenamiento del [ROADMAP](../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029): que la base deje de crecer por los huecos y que devuelva al disco, una vez, lo que ya acumuló.

Fuera de alcance:

- **Cambiar cómo indexa `replace_doc`** (el enfoque B de la exploración). Baja los huecos pero no los elimina, y no toca `memory_vectors`.
- **Lo de [docs-index-footprint](../docs-index-footprint/exploration.md)** (148): la copia del texto en `project_doc_fts_content` y las raíces cuya carpeta falta.
- **`auto_vacuum`**, el tamaño de bloque de `vec0` y los vectores int8.
- **Los snapshots:** no se escribe ninguno nuevo y no cambia su poda.
- Ningún resultado de búsqueda, ranking ni contrato MCP.

## Hecho

Decisión pura (`crates/clawg-core/src/memory/upkeep/compaction.rs`):

- H1. Dados los bloques de una partición con menos de 1.024 huecos entre todos los que no son el más nuevo, cuando se decide qué mover, entonces MUST NOT moverse ningún bloque → `compaction::tests::fewer_holes_than_a_chunk_move_nothing`
- H2. Dados los bloques de una partición con 1.024 huecos o más fuera del más nuevo, cuando se decide qué mover, entonces MUST moverse cada bloque con huecos salvo el más nuevo, del más viejo al más nuevo → `compaction::tests::a_chunk_of_holes_moves_every_chunk_with_holes_but_the_newest`
- H3. Dado un bloque sin huecos, cuando se decide qué mover, entonces MUST NOT moverse → `compaction::tests::a_full_chunk_stays`

Sobre una base sembrada con huecos por borrados reales:

- H4. Dada una partición de `project_doc_vectors` con huecos, cuando se compacta, entonces MUST quedarle exactamente ⌈vivos / 1.024⌉ bloques → `compaction::tests::a_compacted_partition_holds_no_more_chunks_than_it_needs`
- H5. Dada una tabla compactada, entonces cada `rowid` vivo MUST conservar su vector byte a byte → `compaction::tests::every_live_row_keeps_its_vector`
- H6. Dada una búsqueda de memorias y una de docs, cuando se compacta, entonces MUST devolver los mismos ids en el mismo orden que antes → `compaction::tests::a_search_answers_the_same_after_a_compaction`
- H7. Dada una partición sin huecos suficientes al lado de otra con huecos, cuando se compacta, entonces la primera MUST conservar sus bloques → `compaction::tests::a_partition_without_holes_is_left_as_it_is`
- H8. Dado `memory_vectors`, que no tiene partición, con huecos, cuando se compacta, entonces MUST quedarle ⌈vivos / 1.024⌉ bloques → `compaction::tests::the_memory_vectors_compact_too`
- H9. Dada una compactación terminada, cuando se corre otra vez, entonces MUST NOT mover ninguna fila → `compaction::tests::a_second_compaction_moves_nothing`
- H10. Dado un bloque, cuando se mueve, entonces sus filas MUST moverse en una sola transacción, y un error a mitad MUST dejar el bloque como estaba → `compaction::tests::a_failed_move_leaves_the_chunk_as_it_was`

El mantenimiento:

- H11. Dada una base con huecos, cuando corre una pasada de mantenimiento, entonces MUST compactar las dos tablas, y el evento `maintenance` MUST llevar `moved_chunks` y `moved_rows` → `maintenance::tests::a_pass_compacts_the_vector_tables`
- H12. Dado un `project_doc_fts` con varios segmentos, cuando corre una pasada, entonces MUST quedar en uno solo y una búsqueda de docs MUST devolver lo mismo → `maintenance::tests::a_pass_merges_the_docs_text_index`

`clawg compact`:

- H13. Dado el daemon corriendo, cuando se corre `clawg compact`, entonces MUST rechazarse sin escribir `memory.db` → `crates/clawg-cli/tests/binary.rs::compact_refuses_while_the_daemon_runs`
- H14. Dada una base con huecos y el daemon detenido, cuando se corre `clawg compact`, entonces el archivo MUST achicarse, MUST NOT quedar un `-wal` con contenido, y las memorias, los vectores y los pasajes MUST seguir iguales → `binary.rs::compact_gives_the_holes_back_to_the_disk`
- H15. Dada una base sin huecos, cuando se corre `clawg compact`, entonces MUST terminar en 0 y decir que no movió nada → `binary.rs::compact_on_a_compact_store_moves_nothing`

Lo que no cambia:

- Nada fuera de `crates/clawg-core/src/memory/upkeep/{compaction,maintenance,secrets,mod}.rs`, `crates/clawg-cli/src/{cli,main,compact}.rs`, sus tests, `openspec/specs/storage/spec.md`, `openspec/specs/metrics/spec.md` y `docs/reference/commands.md`.
- No se afloja ni se borra ningún test existente.

## Medición

Antes de archivar, sobre una copia de `prod` hecha con `sqlite3 ... ".backup"` desde `?mode=ro`, nunca sobre `prod`:

- **El tamaño:** con `clawg compact` sobre la copia (con `CLAWG_TEST_HOME` apuntando a la carpeta de la copia), `memory.db` MUST bajar al menos 200 MiB. La línea base es 973 MiB; lo esperado son unos 690 MiB.
- **El costo de la pasada diaria:** sobre otra copia sin compactar, ninguna transacción de mover un bloque MUST pasar 1 s, porque los hooks tienen 3 s. Se lee en el log de la pasada, que dice el tiempo de la más larga.
- **Las búsquedas:** las 10 búsquedas de memorias y las 10 de docs que se elijan antes de compactar MUST devolver los mismos ids en el mismo orden después.

No toca ranking, así que no pide `rag-eval`.

## Decisión

**1. Se mueven los bloques con huecos, uno por transacción, en el mantenimiento diario.** Para cada tabla y cada partición, se leen los bloques de `<t>_chunks` y los vivos de cada uno en `<t>_rowids`. Las filas de un bloque con huecos se borran y se vuelven a insertar con el mismo `rowid`, el mismo vector y la misma partición. Así caen en el bloque más nuevo, y el bloque viejo queda vacío y se libera. Al terminar, cada partición tiene sus bloques llenos más uno al final.

| Alternativa | Por qué no |
|---|---|
| Reconstruir la partición entera en una sola transacción | La partición más grande de `prod` tiene 24.831 pasajes: la transacción ocuparía la conexión única durante segundos y haría esperar a los hooks. |
| No dejar huecos en `replace_doc` (enfoque B) | Un pasaje nuevo o quitado sigue dejando un hueco, y `memory_vectors` queda igual. |
| Usar `UPDATE` sobre el vector | Sobrescribe en el mismo lugar (`write_reembed_batch`, `maintenance.rs:640-646`) y no mueve nada. |

Leer `<t>_chunks` y `<t>_rowids` ata el código al formato de sqlite-vec 0.1.9. Si una versión nueva lo cambia, los tests de H4 a H9 fallan en el CI antes de que llegue a una base.

**2. Se mueve cuando los huecos fuera del bloque más nuevo suman un bloque o más.** Así se libera al menos un bloque, que es lo mínimo que la compactación puede devolver. Es una función pura de la lista de vivos por bloque.

| Alternativa | Por qué no |
|---|---|
| Ocupación por debajo del 50 % (la cifra de la investigación) | Una partición chica tiene ocupación baja sin ningún hueco: un bloque de 1.024 con 312 pasajes está al 30 %. Se movería todos los días sin liberar nada. |

**3. Devolver lo acumulado al disco: `clawg compact`, con el daemon detenido.** Hace la misma compactación sobre todas las tablas, `optimize` sobre los dos FTS, `VACUUM` y un checkpoint que vacía el WAL. Abre la base como `clawg purge`, con el lock de mantenimiento (`open_to_rewrite`, `secrets.rs:432-447`), y termina como ella (`leave_no_old_copy`, `:449-460`). Después de eso, el mantenimiento diario deja las páginas que libera en la lista libre de SQLite, que los guardados siguientes reutilizan, así que el archivo deja de crecer por los huecos.

| Alternativa | Por qué no |
|---|---|
| `VACUUM` dentro del daemon | Tarda 7,8 s sobre 1 GB, con la conexión tomada (los hooks tienen 3 s), y necesita libre en disco el tamaño de la base. |
| `auto_vacuum=INCREMENTAL` | Igual exige un `VACUUM` completo una vez, cambia cada apertura de la base, y con la compactación diaria no hace falta. |

**4. `clawg compact` no escribe un snapshot antes.** Igual que `purge`: cada bloque se mueve en su transacción, `VACUUM` es atómico, y ninguna memoria, vector ni pasaje cambia de contenido. La referencia de `compact` recomienda correr `clawg backup` antes.

| Alternativa | Por qué no |
|---|---|
| Un snapshot `pre-compact` automático | Suma un archivo del tamaño de la base (casi 1 GB en `prod`) justo cuando se busca achicarla, y un motivo nuevo en la poda (`to_prune`, `crates/clawg-core/src/memory/store/backup.rs:305`). |

**5. `optimize` va todos los días sólo sobre `project_doc_fts`.** Recupera 16 MiB en 0,7 s porque el índice de docs se reescribe a menudo. Sobre `memory_fts` recupera 0,3 MiB, así que sólo lo corre `clawg compact`.

**6. Este cambio va antes que docs-index-footprint (148).** La rutina que mueve bloques es la que 148 reutiliza si su migración reconstruye `project_doc_vectors`.

## Datos y vuelta atrás

- **Sin migración.** No cambia el esquema, ningún identificador ni ningún estado. Cada fila conserva su `rowid`, que es el `id` de su memoria o de su pasaje.
- **El formato** de los bloques compactados es el que sqlite-vec 0.1.9 escribe siempre, así que un clawg anterior abre y busca sobre una base compactada. La vuelta atrás es instalar la versión anterior, sin nada que deshacer.
- **Un corte a mitad:** cada bloque se mueve en su transacción (H10). Un corte deja los bloques ya movidos compactados y el resto como estaba, y la pasada siguiente sigue desde ahí.
- **La prueba con datos de antes:** los tests siembran los huecos con los mismos `DELETE` que hacen hoy `delete_doc` y el borrado de memorias, sobre el esquema actual.

## Pasos

1. H1 a H3 fallan porque la función no existe. Se escribe `chunks_to_move`, pura. → `feat(store): decide which vector chunks a compaction moves`
2. H4 a H10 fallan. Se escriben la lectura de bloques por tabla y partición y `move_chunk`, que mueve un bloque en una transacción. → `feat(store): compact a vector table by moving the rows of its chunks with holes`
3. H11 y H12 fallan. El mantenimiento llama a la compactación, un bloque por `conn.call`, después corre `optimize` sobre `project_doc_fts` y suma `moved_chunks` y `moved_rows` al evento. Se actualiza la fila de `maintenance` en `openspec/specs/metrics/spec.md`. → `feat(maintenance): compact the vector tables and merge the docs text index every day`
4. H13 a H15 fallan. Se agrega `clawg compact [--profile P]`: `open_to_rewrite` y `leave_no_old_copy` pasan a `pub(crate)`. → `feat(cli): add clawg compact to give a store's holes back to the disk`
5. Se agrega la sección de compactación a `openspec/specs/storage/spec.md` y la entrada de `clawg compact` a `docs/reference/commands.md`. → `docs(storage): say how the vector tables are compacted and how the space goes back to the disk`
6. La medición sobre la copia de `prod` (local), anotada abajo.

## Registro

- Plan aprobado por la persona el 2026-12-06.
- Paso 2: H10 no tiene test propio. Para cortar `move_chunk` a mitad de su transacción haría falta el `progress_handler` de rusqlite, que viene con la feature `hooks` (el workspace no la compila: `Cargo.toml:35`), o un parámetro sólo para el test. Las dos cosas agregan algo sin un uso real. La atomicidad sale de que `move_chunk` lee, borra e inserta dentro de un solo `c.transaction()` … `commit()`, y un error devuelto antes del `commit` descarta la transacción.
- Paso 1: se sumó `a_partition_of_one_chunk_moves_nothing`, que fija el caso de una partición con un solo bloque y el de ninguno.
- Paso 3: H12 comprueba que `project_doc_fts_data` queda con menos filas y que una búsqueda devuelve lo mismo, no que quede un solo segmento: FTS5 no expone la cantidad de segmentos en SQL, y leerla obligaría a decodificar su registro de estructura.
- Paso 3: `a_maintenance_pass_is_an_event_with_what_it_did` suma `moved_chunks` y `moved_rows` a las claves que espera.
- Paso 4: H14 se prueba en `clawg-core` (`compaction::tests::compact_gives_the_holes_back_to_the_disk`, sobre una base en disco) y no en `binary.rs`. Los tests del binario abren `memory.db` sin sqlite-vec, así que no pueden sembrar vectores con huecos; el binario prueba H13 y H15, que no los necesitan.
- Paso 4: los tests del binario se escribieron junto con el comando. Sin el comando fallan porque `clap` rechaza `compact` (sale con 2, no con 0 ni con 1). El test de `compact` en `clawg-core` sí se vio fallar antes, contra una función vacía.
- Paso 4: `clawg compact` sobre una base que nunca se migró no hace nada y termina en 0 (`open_to_rewrite` devuelve `None`).

## Verificación
