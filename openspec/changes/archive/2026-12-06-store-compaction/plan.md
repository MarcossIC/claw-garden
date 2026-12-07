# store-compaction — Plan

Corre en: nube o local (se prueba con el embedder falso); la medición sobre una copia de `prod` es local · Necesita a la persona: para aprobar este plan y, después de publicar, para correr `clawg compact` sobre `prod`

## Problema

`memory.db` crece aunque lo guardado no crezca. El [paso 0](exploration.md#resultado-2026-12-06-prod-con-clawg-0981) lo midió en `prod`: `project_doc_vectors` ocupa 407 MiB con el 39 % de sus lugares vivos y al menos 156.462 huecos (unos 229 MiB), y `memory_vectors` está al 70 % (unos 37 MiB de huecos).

- El índice de docs borra y reinserta todos los pasajes de un archivo que cambió (`replace_doc` → `delete_doc`, `crates/clawg-core/src/memory/project_docs/mod.rs:1117-1148` y `:1183-1195`), con un `id` nuevo de `AUTOINCREMENT` (`crates/clawg-core/migrations/V12__project_docs.sql:23`).
- sqlite-vec 0.1.9 inserta sólo en el bloque más nuevo de la partición: busca el primer lugar libre de ese bloque y, si está lleno, crea otro (`vec0Update_InsertNextAvailableStep`, `sqlite-vec.c:7882-7960`). Un hueco en un bloque anterior no se vuelve a usar. Un bloque se libera sólo cuando queda vacío, y entonces se borra de `_chunks` y de `_vector_chunks00` (`vec0Update_Delete_DeleteChunkIfEmpty`, `sqlite-vec.c:8721-8800`).
- El mantenimiento diario no compacta nada (`run_maintenance_once_at`, `crates/clawg-core/src/memory/upkeep/maintenance.rs:72-135`). El único `VACUUM` y el único `optimize` de los FTS están en `purge` (`crates/clawg-core/src/memory/upkeep/secrets.rs:372-374` y `leave_no_old_copy`, `:449-460`).
- Medido sobre una copia de `prod` el 2026-12-06: `optimize` sobre `project_doc_fts` lo baja de 45,7 a 29,8 MiB en 0,7 s, y sobre `memory_fts` de 8,5 a 8,2 MiB. `VACUUM` tarda 7,8 s sobre la copia de 1 GB y, sin compactar los vectores, recupera 58 MB.

## Objetivo y fuera de alcance

Sirve a los objetivos 1 y 3 y a la meta de almacenamiento del [ROADMAP](../../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029): que la base deje de crecer por los huecos y que devuelva al disco, una vez, lo que ya acumuló.

Fuera de alcance:

- **Cambiar cómo indexa `replace_doc`** (el enfoque B de la exploración). Baja los huecos pero no los elimina, y no toca `memory_vectors`.
- **Lo de [docs-index-footprint](../2026-12-06-docs-index-footprint/exploration.md)** (148): la copia del texto en `project_doc_fts_content` y las raíces cuya carpeta falta.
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

## Ampliación: el espacio vuelve al disco solo

Aprobada por la persona el 2026-12-06, después de la ronda 2: todo tiene que ser automático, sin un comando que haya que acordarse de correr. Reemplaza la decisión 3 como camino principal. `clawg compact` queda como herramienta opcional.

**Problema.** La compactación diaria deja las páginas que libera en la lista libre de SQLite: el archivo deja de crecer, pero no se achica. En la copia de `prod` quedaron 313 MiB libres adentro del archivo. Hoy la base tiene `auto_vacuum = NONE`: `MemoryStore::open` no lo fija (`crates/clawg-core/src/memory/store/db.rs:195-253`).

**Cómo funciona.** Comprobado con `sqlite3` el 2026-12-06:
- En una base nueva, `PRAGMA auto_vacuum = INCREMENTAL` toma efecto sólo si va antes de `PRAGMA journal_mode = WAL`. Después de WAL queda en 0.
- En una base con tablas, toma efecto con un `VACUUM`. Sin el `VACUUM` sigue en 0 para cualquier conexión, así que un intento fallido no deja nada a medias.
- `VACUUM INTO`, que es lo que escribe los snapshots, conserva el modo.

**Lo que se agrega:**
1. **Una base nueva** (`SchemaPlan::Fresh`) nace con `auto_vacuum = INCREMENTAL`, fijado antes de WAL. No se reescribe nada y no se escribe ningún snapshot: alguien que arranca con 0 memorias no ve nada distinto.
2. **Una base existente con `auto_vacuum = NONE`** se convierte una vez al abrir, después de las migraciones y de su snapshot `pre-migration` si las había: `PRAGMA auto_vacuum = INCREMENTAL` y `VACUUM`. Si falla (disco sin lugar, base ocupada), se registra un aviso, la base abre como estaba y el próximo arranque lo intenta de nuevo. Con 0 memorias, la reescritura es de un archivo chico y tarda milisegundos.
3. **El mantenimiento diario**, después de compactar, devuelve al disco las páginas libres de una base incremental con `PRAGMA incremental_vacuum` por tandas, una tanda por llamada a la conexión. El evento `maintenance` suma `returned_pages`.
4. La decisión de qué hacer al abrir es una función pura del plan de esquema y del modo actual.

**Hecho:**
- H16. Dada una carpeta sin `memory.db`, cuando se abre el store, entonces la base MUST quedar con `auto_vacuum = INCREMENTAL` y en WAL, y `backups/` MUST NOT tener ningún snapshot → `db::tests::a_new_store_is_born_returning_its_free_pages`
- H17. Dada una base de una versión anterior, con migraciones pendientes, memorias y vectores, cuando se abre, entonces MUST migrarse con su `pre-migration`, quedar en `INCREMENTAL` y conservar cada memoria y cada vector → `db::tests::an_older_store_migrates_and_then_converts`
- H18. Dada una base al día con `auto_vacuum = NONE` y sin memorias, cuando se abre, entonces MUST quedar en `INCREMENTAL` sin escribir ningún snapshot → `db::tests::an_empty_store_converts_without_a_snapshot`
- H19. Dada la decisión al abrir, entonces una base nueva MUST fijar el modo antes de WAL, una existente en `NONE` MUST convertirse después de migrar, y una ya incremental MUST NOT reescribirse → `db::tests::what_an_open_does_with_the_vacuum_mode` (pura)
- H20. Dada una base en `NONE` cuya reescritura falla, entonces la conversión MUST NOT cambiar sus datos ni su modo, y el intento siguiente MUST convertirla → `db::tests::a_conversion_that_fails_leaves_the_store_as_it_was`
- H21. Dada una base incremental con páginas libres, cuando corre una pasada de mantenimiento, entonces la lista libre MUST quedar vacía y el evento MUST llevar `returned_pages` → `maintenance::tests::a_pass_gives_the_free_pages_back_to_the_disk`
- No cambia nada fuera de `crates/clawg-core/src/memory/store/db.rs`, `crates/clawg-core/src/memory/upkeep/maintenance.rs`, sus tests, `openspec/specs/storage/spec.md`, `openspec/specs/metrics/spec.md`, `docs/reference/commands.md` y `docs/reference/data-profiles.md`.

**Medición,** sobre una copia de `prod` con el binario de debug: el primer arranque convierte la base y su tiempo queda anotado. Después, la pasada diaria compacta y devuelve las páginas: `memory.db` MUST bajar al menos 200 MiB sin correr `clawg compact`, y ninguna tanda de `incremental_vacuum` MUST pasar 1 s.

**Datos y vuelta atrás.** No cambia el esquema ni ninguna fila. `auto_vacuum` es una opción del encabezado del archivo, y cualquier SQLite la lee, así que un clawg anterior abre una base incremental sin notar nada. Para volver a `NONE` a mano: `PRAGMA auto_vacuum = NONE; VACUUM;` con el daemon detenido.

**Costo.** El primer arranque después de actualizar una base grande tarda lo que un `VACUUM` (7,8 s sobre 1 GB con `sqlite3`), dentro de los 60 s que el bridge espera a un daemon (`AUTOSTART_TIMEOUT`, `crates/clawg-cli/src/client.rs:52`). Un hook que justo coincida con ese arranque puede quedarse sin contexto una vez.

| Alternativa | Por qué no |
|---|---|
| Convertir en el mantenimiento diario, con el daemon andando | Tomaría la conexión unos segundos mientras la persona trabaja. El arranque ya es el momento en que se migra. |
| Convertir dentro de una migración | Las migraciones corren en una transacción (`specs/storage`, «Migraciones atómicas») y `VACUUM` no puede ir dentro de una. |
| Dejar sólo `clawg compact` | Pide un paso manual, que es lo que no se quiere. |

**Pasos:**
7. H19 falla: la decisión pura. → `feat(store): decide what opening a store does with its vacuum mode`
8. H16 a H18 y H20 fallan: `open` fija el modo en una base nueva y convierte una existente. → `feat(store): give the store's free pages back to the disk by itself`
9. H21 falla: el mantenimiento corre `incremental_vacuum` por tandas y lo cuenta en el evento. → `feat(maintenance): give the free pages back to the disk every day`
10. Spec (SC5 y SC6), métricas y referencias. `clawg compact` pasa a ser opcional. → `docs(storage): say that the store gives its free pages back by itself`
11. La medición sobre la copia de `prod` y la revisión de la ampliación.

## Registro

- Plan aprobado por la persona el 2026-12-06.
- Paso 2: H10 quedó sin test propio, con el motivo de que cortar `move_chunk` a mitad pedía la feature `hooks` de rusqlite o un parámetro sólo para el test. La revisión mostró una tercera forma que no agrega nada, y H10 se cubrió después (abajo).
- Paso 1: se sumó `a_partition_of_one_chunk_moves_nothing`, que fija el caso de una partición con un solo bloque y el de ninguno.
- Paso 3: H12 comprobaba sólo que `project_doc_fts_data` quedara con menos filas. La revisión mostró que los segmentos se cuentan en `%_idx`, y H12 se completó después (abajo).
- Paso 3: `a_maintenance_pass_is_an_event_with_what_it_did` suma `moved_chunks` y `moved_rows` a las claves que espera.
- Paso 4: H14 se prueba en `clawg-core` (`compaction::tests::compact_gives_the_holes_back_to_the_disk`, sobre una base en disco) y no en `binary.rs`. Los tests del binario abren `memory.db` sin sqlite-vec, así que sembrar vectores con huecos les pediría guardar y borrar miles de memorias por la API del daemon con el embedder falso, lo que es posible pero lento. El binario prueba H13 y H15, que no los necesitan.
- Paso 4: los tests del binario se escribieron junto con el comando. Sin el comando fallan porque `clap` rechaza `compact` (sale con 2, no con 0 ni con 1). El test de `compact` en `clawg-core` sí se vio fallar antes, contra una función vacía.
- Paso 4: `clawg compact` sobre una base que nunca se migró no hace nada y termina en 0 (`open_to_rewrite` devuelve `None`).

- Paso 8: H20 prueba `convert_to_incremental` y no `open`. Para que la base abra pero el `VACUUM` falle hace falta algo que no frene a las migraciones. Otra conexión escribiendo frena las dos, y un lector en WAL no frena el `VACUUM` (comprobado con Python). La conversión se corre dentro de una transacción abierta, que SQLite rechaza igual que una reescritura sin lugar en el disco. Que `open` no falle por ella lo da su firma: devuelve `bool` y `open` no la propaga.
- Después de la revisión de la ronda 1:
  - H10: `a_failed_move_leaves_the_chunk_as_it_was` corta `move_chunk` con un `TEMP TRIGGER` sobre `memory_vectors_rowids` que aborta el insert de la última fila del bloque, después de borrar todas las filas y liberar el bloque. Con `move_chunk` sin transacción, el test falla (se probó cambiando la transacción por la conexión y quitando el `commit`).
  - H12: `a_pass_merges_the_docs_text_index` cuenta los segmentos con `count(DISTINCT segid)` de `project_doc_fts_idx`: más de uno antes, uno después.
  - H14: `compact_gives_the_holes_back_to_the_disk` siembra 200 memorias y 200 pasajes con texto y reindexa la mitad de los pasajes en transacciones propias. Antes y después compara el contenido de `memory`, el de `project_doc_chunk` y una búsqueda en cada FTS.
  - Se sumó una guarda que no estaba en el plan: `plan` deja una tabla como está cuando algún bloque de `<tabla>_vector_chunks00` tiene el rowid oculto distinto de su columna `rowid` (`a_table_whose_chunks_lost_their_rowids_is_left_alone`). sqlite-vec lee los vectores por el primero y libera el bloque por la segunda. En `prod` y en las dos copias medidas los dos coinciden en todos los bloques, antes y después del `VACUUM`.
  - H6 y SC2 aclaran los empates: con dos vectores idénticos, una fila movida puede quedar detrás de su gemela. sqlite-vec recorre los bloques en orden y, en un empate exacto, gana la fila ya acumulada (`sqlite-vec.c:5881`, `:6047`).
  - SC2 limita los ⌈vivos / tamaño⌉ bloques a la partición que SC1 manda mover.
  - Archivos tocados fuera de la lista de «lo que no cambia», todos conexiones que pide el paso 4: `crates/clawg-cli/src/lib.rs` (`pub mod compact`), `crates/clawg-cli/src/secrets.rs` (`Rewrite::Compact` y sus mensajes), `crates/clawg-core/src/memory/mod.rs` (`pub use upkeep::compaction`) y `state.yaml`.
  - Los commits de los pasos 1 a 3 dejan funciones que sólo usan los tests, y eso da `dead_code` en un build sin tests. El último commit está limpio. No se reescribió el historial.

## Verificación

**Los cierres** sobre `886b9da1`, en Windows con `target-test`: `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings` dieron 0. Después de los arreglos de la ronda 1 (`d662ba21`, `12ce8e52`), los dos dieron 0 otra vez sobre `12ce8e52`.

**La medición**, el 2026-12-06, sobre copias de `prod` (0.98.1, 973 MiB) hechas con `sqlite3 ... ".backup"` desde `?mode=ro`, con el binario de debug de `target-test` y `CLAWG_TEST_HOME` apuntando a la carpeta de cada copia. Antes de usarlo se comprobó que el binario lee esa variable (`rg -c -a CLAWG_TEST_HOME`), porque sin la feature `testing` usaría el `~/.clawg-dev` real.

| Qué | Umbral | Resultado |
|---|---|---|
| `clawg compact` | `memory.db` baja al menos 200 MiB | de 972,8 a 647,2 MiB (−325,6 MiB): movió 55.379 filas de 234 bloques en 22,7 s. `memory_vectors` pasó de 86 a 61 bloques y `project_doc_vectors` de 271 a 117 |
| La pasada diaria sobre una copia sin compactar | ninguna transacción de un bloque pasa 1 s | la más larga tardó 409 ms. La compactación entera tardó unos 16 s, repartidos en 234 transacciones, y dejó 80.211 páginas (313 MiB) en la lista libre |
| 10 búsquedas de memorias y 10 de docs, con el modelo real, sobre una copia sin compactar y otra compactada con `clawg compact` | los mismos ids en el mismo orden | iguales, también los puntajes de docs hasta 6 decimales. Las de docs usan dos proyectos cuya carpeta ya no existe, para que el refresco no reindexe a mitad |

Además, una huella de cada `(rowid, vector)` de las dos tablas, leída de las tablas sombra sin sqlite-vec (`<t>_rowids` contra `<t>_vector_chunks00.vectors`), dio igual antes y después de `clawg compact` y de la pasada diaria, igual que los conteos de `memory` y `project_doc_chunk`. En las dos copias y en `prod`, el rowid oculto de `<t>_vector_chunks00` coincide con su columna `rowid` en todos los bloques, también después del `VACUUM`.

**Ronda 1 de la revisión.** `clawg review` no pudo correr: Cursor contestó que el equipo agotó su límite de uso hasta el 2026-12-23, con `gemini-4-carbon-high` y con `gpt-5.3-codex-high` (sesiones `411e2454` y `d865920c`, 0 tokens). Como dice el flujo sin el CLI de Cursor, `change-reviewer` ocupó su lugar, y `revisor-de-cambios` hizo de segundo revisor independiente. Los dos dieron BLOCKED.

| Hallazgo | Quién | Qué se hizo |
|---|---|---|
| H10 sin test (CRITICAL) | los dos | `a_failed_move_leaves_the_chunk_as_it_was`, con un `TEMP TRIGGER` que corta el insert. Falla si se quita la transacción (`d662ba21`) |
| H12 no prueba un solo segmento (CRITICAL) | los dos | se cuenta `count(DISTINCT segid)` de `project_doc_fts_idx` (`d662ba21`) |
| H14 sin pasajes ni memorias con contenido (CRITICAL) | los dos | 200 memorias y 200 pasajes con texto, la mitad reindexados, comparados antes y después, con una búsqueda en cada FTS (`d662ba21`) |
| SC2 dice ⌈vivos / tamaño⌉ también para una partición que no se mueve (WARNING) | los dos | limitado a la partición que SC1 manda mover (`12ce8e52`) |
| Archivos fuera de la lista de «lo que no cambia» (WARNING) | los dos | anotados en el Registro: son las conexiones del paso 4 |
| Commits de los pasos 1 a 3 con `dead_code` en un build sin tests (WARNING) | `change-reviewer` | anotado en el Registro. No se reescribió el historial |
| H6: con vectores idénticos, una fila movida pierde el empate (WARNING) | `revisor-de-cambios` | SC2 lo dice. Las 20 búsquedas reales dieron iguales |
| El rowid oculto de `_vector_chunks00` distinto de su columna haría liberar el blob equivocado (SUGGESTION) | `revisor-de-cambios` | se sumó la guarda en `plan` con su test (`12ce8e52`) |
| La spec enlaza el archivo antes de que exista (SUGGESTION) | los dos | se corrige al archivar si la fecha cambia |
| Fijar `sqlite-vec = "=0.1.9"` (SUGGESTION, anterior) | `change-reviewer` | no se hizo: `Cargo.lock` y `--locked` ya la fijan, y una versión nueva rompe H4 a H9 en el CI antes de llegar a una base. Queda como idea |
| Un bloque con el bitmap en 0 que dejó otra versión nunca se libera (SUGGESTION, anterior) | `revisor-de-cambios` | no se hizo: sqlite-vec 0.1.9 libera un bloque al vaciarlo y `prod` no tiene ninguno así |
| El test de H13 compara la mtime, que un checkpoint del daemon podría mover (SUGGESTION) | los dos | no se cambió: el daemon recién arrancado no escribe `memory.db` en ese lapso |
| Con huecos repartidos, una pasada reescribe casi toda la tabla para liberar pocos bloques (SUGGESTION) | `change-reviewer` | es la decisión 2. En `prod`, la primera pasada tardó unos 16 s en tandas de menos de 0,5 s |

**Ronda 2,** con los mismos dos revisores, sobre `d662ba21`, `12ce8e52` y `7bb3f711`: los dos dieron WARNINGS y lo mergearían como está. Los tres CRITICAL quedaron resueltos, y ninguno encontró un camino que pierda o cambie un vector.

| Hallazgo | Quién | Qué se hizo |
|---|---|---|
| La guarda de `plan` no estaba en el plan aprobado (WARNING) | los dos | se le presenta a la persona para que la acepte |
| Con vectores idénticos, en el corte de `k` puede entrar la gemela en lugar de la fila movida, y eso es una excepción a H6 (WARNING) | `change-reviewer` | SC2 lo dice; se le presenta a la persona |
| El Registro exageraba por qué H14 no está en el binario (WARNING) | `change-reviewer` | dice ahora que es posible pero lento |
| `clawg compact` no dice en su salida cuando la guarda saltea una tabla (SUGGESTION) | `revisor-de-cambios` | no se hizo: sólo pasa en una base que 0.1.9 no escribe, y el daemon y el log lo avisan con `warn` |

**La ampliación (H16 a H21).** Los cierres sobre `1ed27d14`, el último commit: `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings` dieron 0. Antes, clippy marcó `type_complexity` en un helper de test (`48a44902` le dio un alias).

La medición, sobre una copia de `prod` de 973 MiB que abre por primera vez el daemon de esta versión (binario de debug, embedder falso), sin correr `clawg compact`. Se hizo dos veces: con el binario de `fc37a440` y con el de `1ed27d14`.

| Qué | Umbral | Resultado |
|---|---|---|
| El primer arranque convierte la base | dentro de los 60 s del bridge | 23,9 s la primera vez y 8,5 s la segunda, con el archivo ya en la caché del sistema |
| La primera pasada diaria compacta | ninguna transacción de un bloque pasa 1 s | 214 ms y 272 ms |
| Y devuelve las páginas | ninguna tanda pasa 1 s | 73.338 páginas; la tanda más larga tardó 2 ms |
| `memory.db` sin `clawg compact` | baja al menos 200 MiB | de 972,8 a 648,5 MiB (−324 MiB) |

La huella `(rowid, vector)` de las dos tablas y los conteos y largos de `memory` y `project_doc_chunk` dieron iguales antes y después.

**Ronda 3,** con los mismos dos revisores, sobre `d597be50..48a44902`: los dos dieron WARNINGS y lo mergearían. Ninguno encontró un camino que deje una base sin abrir o pierda datos. `change-reviewer` revisó las 30 tablas de las migraciones: todas tienen `INTEGER PRIMARY KEY`, otra clave, `WITHOUT ROWID` o un índice, así que el `VACUUM` conserva sus rowids.

| Hallazgo | Quién | Qué se hizo |
|---|---|---|
| El doc de `check_schema` quedó sobre `VacuumOnOpen` (WARNING) | los dos | vuelto a su lugar (`4b625672`) |
| Sin disco para la copia, la conversión se reintentaba entera en cada arranque (WARNING) | los dos | sólo se intenta con el doble del tamaño de la base libre en el disco (`room_to_convert`, con `fs2::available_space`, que la descarga del modelo ya usa). Con menos, avisa y el arranque sigue rápido (`4b625672`) |
| El checkpoint después de la conversión no decía si un lector lo frenó (SUGGESTION) | `revisor-de-cambios` | se avisa, y H18 comprueba que `-wal` queda en 0 (`4b625672`) |
| La medición no daba la tanda más larga (WARNING) | los dos | el log la dice (`1ed27d14`) y la medición repetida la midió |
| `798a3bd2` deja `vacuum_on_open` usado sólo por tests (WARNING) | `change-reviewer` | anotado; el commit siguiente lo usa |
| H17 escribía la versión 32 a mano (SUGGESTION) | `change-reviewer` | compara con la más alta de `known_migrations()` |
| H20 comparaba los datos sólo después del segundo intento (SUGGESTION) | `change-reviewer` | los compara también después del fallo |

**Pendiente en local, después de publicar:** nada a mano. El primer arranque de la versión nueva en `prod` convierte la base, y la primera pasada diaria, 5 minutos después, la compacta y devuelve el espacio. Se mira en `serve.log` (las líneas «now gives its free pages back» y «gave … free pages») y en `clawg metrics report --metric db.file_bytes --label file=db --by day`, que tiene que bajar de unos 1.000 a unos 650 MiB y dejar de crecer por los huecos.

