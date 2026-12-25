# storage — Especificación

Fuente de verdad del comportamiento actual del almacenamiento: el outbox donde queda un save aceptado hasta que termina de guardarse, el apagado del daemon, la reinyección de lo pendiente al arrancar y la importación del volcado de versiones anteriores, la resolución del directorio de datos, el runner de migraciones y la verificación del esquema, el pooling del modelo y el re-embebido de un store CLS al arrancar, la descarga del modelo (la caché, los plazos de red, un hash por archivo fuera de los hilos del runtime y el origen `CLAWG_HF_BASE_URL`), el ciclo de vida del embedder (soltar el modelo ocioso, recargarlo desde la caché y repararla, recuperar un hilo de inferencia muerto, un solo tokenizer por proceso y la memoria que vuelve al sistema), los snapshots, `clawg backup` y `clawg restore`, la compactación de las tablas de vectores y `clawg compact`, la escritura de `workspace.md`, el log del daemon (su rotación y la versión en su primera línea), y lo que `clawg status`, MCP y el instalador dicen cuando la base no se puede abrir.

**Origen:**
- [data-preservation](../../changes/archive/2026-10-12-data-preservation/proposal.md) (partes A + F), archivado el 2026-10-12.
- [storage-safety-net](../../changes/archive/2026-10-12-storage-safety-net/proposal.md) (partes B + C de data-preservation), archivado el 2026-10-12.
- [project-indexing](../../changes/archive/2026-10-15-project-indexing/proposal.md), archivado el 2026-10-15 (sólo "Contrato de embedding y pooling", el motivo `pre-reembed` y la fila de V12).
- [project-root-guard](../../changes/archive/2026-10-15-project-root-guard/proposal.md), archivado el 2026-10-15 (sólo la fila de V13).
- [ingest-outbox](../../changes/archive/2026-10-15-ingest-outbox/proposal.md), archivado el 2026-10-15 (el outbox, el apagado y el arranque sin volcado, el volcado viejo y la fila de V14). El contrato de `POST /v1/memories` que lo usa está en [`specs/ingest`](../ingest/spec.md).
- [embedder-idle-unload](../../changes/archive/2026-10-17-embedder-idle-unload/proposal.md), archivado el 2026-10-17 (el ciclo de vida del embedder y la reescritura de «El modelo se carga con pooling mean» para `E5Embedder`). El campo `embedder_resident` de `/health` está en [`specs/mcp`](../mcp/spec.md).
- [conflict-candidates](../../changes/archive/2026-10-18-conflict-candidates/proposal.md), archivado el 2026-10-18 (sólo la fila de V15 y «Una base en V14 abre con sus disputas como pares»). La tabla de pares y su conversión están en [`specs/disputes`](../disputes/spec.md).
- [topic-revisions](../../changes/archive/2026-10-18-topic-revisions/proposal.md), archivado el 2026-10-18 (sólo la fila de V16 y «Una base en V15 abre con sus filas sin clave»). Qué hace un save con clave está en [`specs/ingest`](../ingest/spec.md).
- [model-download](../../changes/archive/2026-10-19-model-download/proposal.md), archivado el 2026-10-19 (la «Descarga del modelo», y la recarga desde la caché y su reparación en «Recargar a demanda, una sola vez» y «Una recarga que falla no deja nada roto»). Lo que dice el error de una descarga que agota sus intentos está en [`specs/ingest`](../ingest/spec.md), «Estado en `/health` y `clawg status`».
- [embedder-recovery](../../changes/archive/2026-10-19-embedder-recovery/proposal.md), archivado el 2026-10-19 («Un pánico en la inferencia contesta y suelta la sesión», «Un hilo muerto se recupera en la misma llamada», y el `IdleEmbedder` sin barrido con ocio `0`).
- [outbox-lifecycle](../../changes/archive/2026-10-19-outbox-lifecycle/proposal.md), archivado el 2026-10-19 (el reintento de un fallo pasajero en la misma ejecución, la regla única de `failed`, la pausa del apagado entre pedazos y «Una fila `failed` se reintenta o se descarta»). Lo que contesta un save que falla a medias está en [`specs/ingest`](../ingest/spec.md).
- [shutdown-budget](../../changes/archive/2026-10-20-shutdown-budget/proposal.md), archivado el 2026-10-20 (SIGTERM como apagado ordenado, «Cada fase del apagado tiene tope» y «Las fases caben en `STOP_TIMEOUT`»). Lo que hace `clawg update` cuando `stop` vence está en [`specs/self-update`](../self-update/spec.md).
- [serve-log-rotation](../../changes/archive/2026-10-22-serve-log-rotation/proposal.md), archivado el 2026-10-22 («El log del daemon»).
- [agent-authorship](../../changes/archive/2026-10-22-agent-authorship/proposal.md), archivado el 2026-10-22 (sólo «Una base en V19 abre con los índices por proyecto» y su vuelta atrás).
- [language-preference](../../changes/archive/2026-10-23-language-preference/proposal.md), archivado el 2026-10-23 (sólo «El idioma de cada fila», LP4 y LP5 de esa spec). La preferencia y su archivo están en [`specs/preferences`](../preferences/spec.md).
- [history-import](../../changes/archive/2026-10-24-history-import/proposal.md), archivado el 2026-10-24 (sólo «El proyecto de origen», HI1 de esa spec). Cómo se llena la columna está en [`specs/portability`](../portability/spec.md).
- [import-linear](../../changes/archive/2026-10-24-import-linear/proposal.md), archivado el 2026-10-24 (sólo V25: IL2, su vuelta atrás e IL3). Que la importación llegue a sus filas por índice está en [`specs/portability`](../portability/spec.md) (IL1 e IL5).
- [import-undo](../../changes/archive/2026-10-24-import-undo/proposal.md), archivado el 2026-10-24 (sólo V26, «El diario de los imports», IU6, y el motivo `pre-undo` en la poda). Qué escribe el diario y cómo se deshace un import está en [`specs/portability`](../portability/spec.md) (IU1 a IU5).
- [ram-footprint](../../changes/archive/2026-10-24-ram-footprint/proposal.md), archivado el 2026-10-24 (sólo «Cada carga dice quién la pidió y cuánto costó», RF4 de esa spec). Las series de memoria con que se lee en uso real están en [`specs/metrics`](../metrics/spec.md) (R6 y R8).
- [project-locators](../../changes/archive/2026-10-27-project-locators/proposal.md), archivado el 2026-10-27, su entrega 1, que sale en 0.65.0 (sólo V27, «Los proyectos y sus carpetas», y su vuelta atrás). Qué hace el registro con las tablas nuevas está en [`specs/project`](../project/spec.md) (PL1 a PL10). Su entrega 2a, en la misma versión: V28, «La lápida y el diario de las uniones», su vuelta atrás y el motivo `pre-merge`; qué hacen una unión y su deshacer está en `specs/project` (PL11 a PL20). Su entrega 2b, en la misma versión: V29, «La marca de borrado y su diario», su vuelta atrás y el motivo `pre-delete`; qué hacen borrar un proyecto y su deshacer está en `specs/project` (PL21 a PL31). Su entrega 3b, en la misma versión: V30, «Las subcarpetas declaradas», y su vuelta atrás; qué hacen las declaraciones está en `specs/project` (PL43 a PL52). Su entrega 4, en la misma versión: V31, «El diario del registro de un import», y su vuelta atrás; qué anota un import y qué retira su `--undo` está en `specs/project` (PL53 a PL65).
- [ram-footprint-gates](../../changes/archive/2026-10-29-ram-footprint-gates/proposal.md), archivado el 2026-10-29, que sale en 0.67.0 (RM1 a RM4: la vista de sólo lectura del ONNX en la carga, la carga y la reparación que no se pisan, el pico privado de cada carga en Windows y el contrato de embedding fijado por un test). Lo que el refresco de docs reutiliza está en [`specs/project-docs`](../project-docs/spec.md) (RM5).
- [import-job](../../changes/archive/2026-10-30-import-job/proposal.md), archivado el 2026-10-30, que sale en 0.68.0 (sólo IJ18: el apagado con un trabajo de importación activo, que cambia «Cada fase del apagado tiene tope»). Qué es un trabajo de importación está en [`specs/portability`](../portability/spec.md) (IJ1 a IJ11).
- [docs-index-speed](../../changes/archive/2026-11-01-docs-index-speed/proposal.md), archivado el 2026-11-01, que sale en 0.73.0 (sólo IS4: el caso de `e5_golden` con el orden en que el refresco de docs entrega los textos, en «Los mismos vectores que fastembed»). El orden y la cola están en [`specs/project-docs`](../project-docs/spec.md), «La cola del refresco».
- [embedder-footprint](../../changes/archive/2026-11-03-embedder-footprint/proposal.md), archivado el 2026-11-03, cuyo código salió en 0.71.0 (sólo EF1: los hilos de la sesión, con su respaldo, en «Los mismos vectores que fastembed»).
- [retire-legacy-kinds](../../changes/archive/2026-11-07-retire-legacy-kinds/proposal.md), archivado el 2026-11-07, que sale en 0.79.0 (V32 y su vuelta atrás, RL1, y «Nadie más lee las tablas», RL4, en «Las tablas que retira V32»; el KNN único está en [`specs/retrieval`](../retrieval/spec.md), RL4, y los diarios de proyectos en [`specs/project`](../project/spec.md), RL2). Los requisitos de ese cambio se numeran R1 a R10 allí y RL1 a RL10 acá, para no chocar con los ids de cada spec.
- [store-boundary](../../changes/archive/2026-11-12-store-boundary/proposal.md), archivado el 2026-11-12, que sale en 0.84.0 (SB1, SB2, SB4, SB5, SB6, SB7 y SB9, en «El límite del almacenamiento»: la conexión de SQLite es del núcleo, los errores de almacenamiento son un `StorageError` opaco con una sola traducción, `MemoryRuntime::close` dice si cerró y la superficie pública de `memory` es la que usan los otros crates). Sus R1 a R10 son SB1 a SB10 acá y en las demás specs, para no chocar con los ids de cada una. SB3 (las carpetas de un proyecto) está en [`specs/project`](../project/spec.md); SB8 está en [`specs/portability`](../portability/spec.md) (los imports en curso) y en [`specs/sharing`](../sharing/spec.md) (`sharing.json`). SB10, que un cliente no ve ningún cambio, es de conservación y no se consolida.
- [save-pairs](../../changes/archive/2026-11-17-save-pairs/proposal.md), archivado el 2026-11-17, que sale en 0.88.0 (sólo «Un replay retoma donde quedó»: las piezas anotadas siembran los saves con que ya se emparejaron). El resto está en [`specs/disputes`](../disputes/spec.md) y [`specs/pieces`](../pieces/spec.md).
- [domain-types](../../changes/archive/2026-11-20-domain-types/proposal.md), archivado el 2026-11-20, que sale en 0.90.0: el tipo y el estado de una fila se leen como `Stored<T>`, con `Other(texto)` para un nombre que este código no conoce, y los literales que el SQL compara son nombres conocidos. Sus R1, R3, R4 y R6 se numeran DT1, DT3, DT4 y DT6 aquí, al final de este archivo, para no chocar con los ids de cada spec. Su R2 y su R5 (la búsqueda, el listado y los filtros de la API) se numeran DT2 y DT5 en [`specs/retrieval`](../retrieval/spec.md), y usan las definiciones de «Nombre conocido» y «Nombre desconocido» de este archivo. Qué decide cada tipo con un nombre desconocido está en [DT4](#dt4-las-decisiones-se-toman-sobre-el-enum).
- [store-compaction](../../changes/archive/2026-12-06-store-compaction/plan.md), «Compactación» (SC1 a SC6).

## Definiciones

- **Save aceptado:** uno que respondió `201` o `202`: su fila está confirmada en el outbox, o ya terminó de guardarse ([`specs/ingest`](../ingest/spec.md), «Aceptar es durable»).
- **Outbox:** la tabla `ingest_outbox` de `memory.db` (migración V14, `crates/clawg-core/migrations/V14__ingest_outbox.sql`). Una fila por save aceptado y no terminado: `operation_id` y `agent_id` (únicos juntos), `content` (el texto ya enmascarado, en su propia columna para que `purge` lo encuentre con `instr`), `event` (el `MemoryEvent` en JSON con `content` vacío), `state` (`pending` o `failed`), `attempts`, `last_error`, `progress`, `created_at` y `updated_at`. El `id` es `AUTOINCREMENT` porque el worker recuerda por id las filas que ya tomó en esta ejecución, y un id reusado se leería como una ya vista.
- **Progreso:** la lista de posiciones de un save ya escritas (`NotedPiece`, `outbox.rs:86`): para cada una, su posición, el hash de su texto, la fila de `memory` que la tiene, si este save la insertó o la reforzó, y la cabecera con la que se embebió.
- **Tope de intentos (`MAX_ATTEMPTS`, `outbox.rs:26`):** 3.
- **Toma:** `outbox_claim` de una fila (`outbox.rs:299`), que gasta un intento.
- **Fallo pasajero:** `IngestFailure::EmbedderUnavailable`: el modelo no está, o su recarga no pudo hacerse.
- **Apagado ordenado:** el que empieza con Ctrl-C, con SIGTERM (Unix) o con `POST /v1/shutdown`. Un SIGKILL, o en Windows el fin del proceso, no es un apagado ordenado.
- **Plazo de drenaje (`DRAIN_DEADLINE`, `crates/clawg-core/src/runtime.rs:56`):** el tiempo máximo que el apagado dedica a ingerir lo encolado.
- **Volcado viejo:** el archivo `<data>/ingest-pending.jsonl` (`SPILL_FILE`, `crates/clawg-core/src/memory/ingest/spill.rs:11`), un `MemoryEvent` en JSON por línea, que las versiones anteriores al outbox escribían en un apagado ordenado. Ninguna versión actual lo escribe.
- **Directorio de backups:** `<data>/backups/` (`backups_dir`, `crates/clawg-core/src/paths.rs`).
- **Snapshot:** una copia completa y autónoma de `memory.db` hecha con `VACUUM INTO`. Incluye lo commiteado en el WAL y no tiene archivo WAL propio.
- **Motivo** de un snapshot (`Reason`, `crates/clawg-core/src/memory/store/backup.rs:129`): `pre-migration`, `pre-restore` y `pre-reembed` son **automáticos**; `manual` es el de `clawg backup`.
- **Plan de esquema** (`SchemaPlan`, `backup.rs:73`): la comparación entre el historial de `refinery_schema_history` y las migraciones embebidas en el binario. `Fresh` (sin historial), `UpToDate`, `Pending { from, to }` (un prefijo; faltan de `from + 1` a `to`), `Newer { db, binary }` (una versión aplicada mayor que la última del binario) o `Diverged { version }` (otro nombre o checksum, o un hueco).
- **Nombre conocido:** uno de los siete de `MemoryType::ALL` (`crates/clawg-core/src/memory/domain/record.rs:107`) para `memory_type`, o uno de los tres de `MemoryStatus::ALL` (`record.rs:201`: `active`, `superseded`, `disputed`) para `status`.
- **Nombre desconocido:** cualquier otro texto de esas columnas, escrito por otra versión o por un import. `observation`, el `DEFAULT` de `memory_type` en `crates/clawg-core/migrations/V1__init.sql:11`, es uno.
- **Leer:** sacar el valor de una columna de `memory`, de una fila del outbox o de un diario, o de un cuerpo JSON que mandó un daemon.

## Apagado sin pérdida

### Un save aceptado está en el outbox hasta que termina

Un save que termina de guardarse MUST NOT dejar su fila. Cada pieza que el worker inserta o refuerza MUST anotar su posición en el progreso de la fila en la misma transacción que la escribe (`apply_note`, `crates/clawg-core/src/memory/ingest/outbox.rs:118`, llamado desde `insert_noting` y `reinforce_noting`). El vínculo de `memory_piece` ([`specs/pieces`](../pieces/spec.md)) y el borrado de la fila MUST ir en una transacción (`outbox_finish`, `outbox.rs:459`, que usa `link_in`, `crates/clawg-core/src/memory/retrieval/pieces.rs:225`). Las copias repetidas dentro del mismo save se refuerzan después de anotar su posición y sin nota: un kill en ese punto pierde a lo sumo un refuerzo, nunca agrega uno.

#### Escenario
- GIVEN un daemon con el embedder listo
- WHEN un save de 3 piezas responde `201`
- THEN el outbox está vacío y `memory_piece` tiene las 3 piezas

**Tests:** `a_confirmed_save_leaves_no_outbox_row` (`crates/clawg-cli/tests/api.rs`; comprueba el outbox vacío, no el vínculo); `each_piece_is_noted_with_the_row_it_wrote` (`worker.rs`, mod tests); `finishing_links_the_pieces_and_drops_the_row_together` y `a_note_inside_a_transaction_is_the_progress_the_next_claim_reads` (`outbox.rs`, mod tests).

### Un replay retoma donde quedó

Al tomar una fila con progreso, el worker MUST saltar las posiciones anotadas, MUST NOT reforzar sus filas y MUST vincular cada una con la cabecera anotada (`ingest_pieces`, `worker.rs:975`). Las piezas anotadas que la toma anterior insertó (`NotedPiece.inserted`, sin las absorbidas por el dedup) siembran los saves con que ya se emparejaron antes de probar la primera pieza nueva (`resumed_rows` de `gate_pieces`, `worker.rs:871`), así que una pieza de esta toma no anota un segundo par con ninguno de ellos ([`specs/disputes`](../disputes/spec.md), «El detector anota candidatas»). Si el progreso no encaja con el troceo de hoy (nombra una posición que no existe, repite una, o el hash anotado no es el del texto de esa posición), MUST descartarlo con un warn y seguir por el dedup (`resume_positions`, `outbox.rs:98`, pura): sin saber qué fila tiene cada pieza, el dedup es lo único que evita duplicarlas.

#### Escenario
- GIVEN un save de 3 piezas o más cuyo progreso anota las dos primeras, como si el proceso hubiera muerto antes de la tercera
- WHEN el worker toma la fila
- THEN inserta sólo la tercera, el `access_count` de cada pieza sigue en 1 y `memory_piece` tiene todas con la cabecera original en las piezas posteriores a la primera

**Tests:** `a_replayed_save_resumes_after_its_last_noted_piece` y `progress_that_does_not_fit_the_split_is_dropped` (`worker.rs`, mod tests); `resume_positions_places_each_noted_piece_and_refuses_one_that_does_not_fit` (`outbox.rs`, mod tests).

### Una entrega doble se salta

El worker MUST tomar cada fila a lo sumo una vez por ejecución (`take_row`): una fila que el handler escribió antes de la lectura de arranque llega también por el canal. Esa copia la reconoce `StartupRows` (`worker.rs:217`), que guarda sólo los ids que encontró la lectura de arranque y no crece en toda la ejecución, porque el replay corre antes que el canal y una fila escrita después de la lectura llega una sola vez. Una fila que ya no existe, o que está `failed`, MUST saltarse sin escribir nada (`Claimed::Skip`, `outbox.rs:140`). Si la segunda entrega trae un canal de respuesta y la primera vino de la lectura de arranque, el que espera recibe el reporte de la primera.

#### Escenario
- GIVEN una fila pendiente que llega por la lectura de arranque y por el canal
- THEN se procesa una vez y la fila del texto tiene `access_count = 1`

**Tests:** `a_row_delivered_twice_is_ingested_once` y `only_the_channel_copy_of_a_start_up_row_is_a_second_delivery` (`worker.rs`, mod tests); el salto de una fila inexistente o `failed` lo cubre `claiming_spends_an_attempt_and_gives_up_once_none_is_left` (`outbox.rs`, mod tests), a nivel del store y no del worker.

### Intentos y fallo a la vista

Tomar una fila MUST sumar un intento antes de procesarla (`outbox_claim`, `outbox.rs:299`). Si la fila ya tenía `MAX_ATTEMPTS`, MUST quedar `failed` con la causa `the daemon stopped N times while ingesting this save`, sin procesarse, y el worker MUST seguir con la siguiente (`claim_step`, `outbox.rs:65`, pura): tres cortes del proceso seguidos con el mismo save dicen que el save es lo que lo mata.

Un fallo del worker MUST anotar su causa en `last_error` (`outbox_fail`, `outbox.rs:346`). Una fila MUST pasar a `failed` sólo cuando gastó `MAX_ATTEMPTS` tomas que terminaron en un fallo no pasajero o en la muerte del proceso (`after_failure`, `outbox.rs:76`, pura, y `claim_step`), o cuando su `event` ya no parsea, que MUST darse por perdida con esa causa en vez de bloquear a las demás (`outbox_pending`, `outbox.rs:486`). Un fallo no pasajero que no llega al tope deja la fila `pending` para el próximo arranque, no para la misma ejecución, porque el mismo texto falla igual. Un fallo pasajero y una pausa del apagado (abajo) MUST devolver su intento.

Si el handler contesta al que guardó un fallo no pasajero sin pedazos guardados (`500`), MUST borrar la fila; con pedazos guardados o con un fallo pasajero MUST conservarla ([`specs/ingest`](../ingest/spec.md), «Un fallo del worker llega al que guardó»). Una fila `failed` MUST NOT borrarse sola: queda a la vista en `/health` ([`specs/ingest`](../ingest/spec.md), «Estado del outbox en `/health`») hasta que el usuario la reintenta o la descarta (abajo).

#### Escenario: evento que corta el proceso
- GIVEN una fila con `attempts = 3`
- WHEN el worker la toma
- THEN queda `failed`, no se escribe ninguna memoria y la fila siguiente se procesa

#### Escenario: fallo después de un `202`
- GIVEN un save aceptado con el embedder cargando y un embedder cuyo vector rompe el insert (NaN)
- WHEN el worker lo procesa
- THEN la fila queda `pending` con `attempts = 1` y `last_error` con la causa (`store insert failed: …`)

#### Escenario: fallo contestado
- GIVEN un daemon con un embedder cuyo batch falla
- WHEN un save responde `500 ingest_failed`
- THEN el outbox está vacío

**Tests:** `claim_step_processes_until_the_attempts_run_out`, `after_failure_fails_a_row_only_at_the_cap_and_hands_back_a_transient_attempt` y `a_pause_hands_back_its_attempt` (`outbox.rs`, mod tests); `claiming_spends_an_attempt_and_gives_up_once_none_is_left`, `a_failure_keeps_its_cause_and_a_transient_one_its_attempt` y `an_event_that_does_not_parse_is_given_up_with_its_cause` (`outbox.rs`, mod tests); `a_row_that_stopped_the_process_three_times_fails_and_the_next_one_runs` y `a_failure_after_the_answer_stays_in_the_outbox_with_its_cause` (`worker.rs`, mod tests); `a_failure_the_caller_was_told_leaves_no_outbox_row` (`tests/api.rs`).

### Un fallo pasajero se reintenta en la misma ejecución

Tras un fallo pasajero de un save con fila, el worker MUST anotar la causa y devolver el intento, MUST contestar al que espera, si lo hay, y MUST tomar la misma fila otra vez tras `retry_delay(n)` (`worker.rs:118`, pura): 1 s la primera vez, el doble cada vez siguiente, a lo sumo 60 s (`MAX_RETRY_DELAY`, `worker.rs:114`, el mismo minuto en que `IdleEmbedder` recupera a lo sumo un hilo muerto). Mientras espera MUST NOT tomar otro evento (`memory_worker`, `worker.rs:303`): dos saves con la misma clave se aplican en el orden en que se aceptaron, y lo que espera detrás fallaría igual. Si en la espera empieza un drenaje, o ya no queda quien lo pida, el worker MUST dejar el save en su fila, con el intento ya devuelto, y terminar como con un evento sin empezar (`wait_to_retry`, `worker.rs:508`). Un evento sin fila MUST informarse como antes, sin reintento. No hay barrido del outbox: las filas que esperan en el canal también están `pending` y el worker no las ve hasta recibirlas.

Una fila de la lectura de arranque que se reintenta retiene también la copia que llegó por el canal con la respuesta de quien la guardó, y ese llamante ve `202 unconfirmed` al vencer su espera. Sólo ocurre con un save aceptado entre que el daemon escucha y que el worker lee el outbox.

#### Escenario: el modelo vuelve
- GIVEN un save con fila y un embedder que responde `NotReady` una vez y después funciona
- WHEN el worker lo procesa
- THEN el save queda guardado y su fila borrada sin reiniciar el worker

#### Escenario: el orden se conserva
- GIVEN dos saves con la misma `topic_key`, el primero con un fallo pasajero
- WHEN el worker termina los dos
- THEN la versión viva de la clave es la del segundo

#### Escenario: un drenaje durante la espera
- GIVEN un save que espera su reintento
- WHEN empieza un drenaje
- THEN el worker termina y la fila queda `pending` con los intentos que tenía antes de tomarla

**Tests:** `retry_delay_doubles_up_to_a_minute`, `a_transient_failure_is_retried_in_the_same_run`, `a_save_behind_a_retried_one_waits_for_it` y `a_drain_during_a_retry_leaves_the_row_pending` (`worker.rs`, mod tests).

### Una fila `failed` se reintenta o se descarta

`MemoryRuntime::retry_failed` y `discard_failed` (`crates/clawg-core/src/runtime.rs:267` y `:282`), detrás de `POST /v1/outbox/retry` y `POST /v1/outbox/discard` (`{"operation_id", "agent_id"?}`, `crates/clawg-cli/src/daemon/api/outbox.rs`) y de `clawg outbox retry|discard <OPERATION_ID> [--agent NAME]` (`crates/clawg-cli/src/outbox.rs`), MUST actuar sobre la fila `failed` de ese `operation_id`: la del agente nombrado, o la única que lo tenga (`outbox_find_failed`, `outbox.rs:382`). MUST responder `404` sin fila, y `409` con una fila `pending` (el worker puede estar en ella), con un `operation_id` que tienen varios agentes (la frase de `error` los nombra) y, sólo al reintentar, con un evento que ya no parsea (`OutboxActionError::Unreadable`): descartar no lee el evento. Un `operation_id` inválido es un `400`, como en un save. El comando va por el daemon en marcha y MUST NOT arrancar uno.

- **Reintentar** MUST escribir otra vez la fila, en una transacción, con otro `id`, `pending`, `attempts = 0`, sin `last_error` y con su progreso (`outbox_requeue`, `outbox.rs:420`), y encolarla. Otro `id` porque el worker reconoce por `id` las filas de su lectura de arranque, y tomaría una que estaba `pending` al arrancar por la segunda entrega de sí misma. Si la cola no la admite, la fila queda `pending` para el próximo arranque y la respuesta lo dice (`queued: false`).
- **Descartar** MUST borrar suavemente, con el borrado de siempre (`delete_memory_core`), los pedazos que ese save insertó según su progreso y siguen vivos, y después la fila. Como el save no terminó, su revisión no corrió y la versión anterior de su clave sigue viva: borrar sus pedazos no revive nada. `clawg undelete` trae cada uno. La respuesta los nombra, y el `operation_id` queda libre otra vez.

#### Escenario: reintentar
- GIVEN una fila `failed` con `operation_id` `op-1` y un embedder que funciona
- WHEN se reintenta `op-1`
- THEN la memoria queda guardada y el outbox vacío

#### Escenario: descartar
- GIVEN una fila `failed` cuyo save insertó un pedazo
- WHEN se descarta
- THEN el pedazo queda borrado, la respuesta lo nombra, el outbox está vacío y un save con `op-1` vuelve a guardarse

**Tests:** `retrying_a_failed_row_writes_it_again_under_a_new_id`, `only_a_failed_row_is_retried_or_discarded` y `an_operation_id_two_agents_hold_is_ambiguous` (`outbox.rs`, mod tests); `a_failed_save_is_retried_by_its_operation_id`, `discarding_a_failed_save_deletes_the_pieces_it_inserted` y `a_pending_or_shared_operation_id_is_refused` (`tests/api.rs`); `outbox_takes_an_action_an_operation_id_and_an_agent` (`cli.rs`, mod tests); `outbox_reports_say_what_was_done` (`crates/clawg-cli/src/outbox.rs`, mod tests).

### Ningún save aceptado se pierde en un apagado ordenado

En un apagado ordenado, cada save aceptado MUST terminar en uno de dos lugares: guardado en la base (o absorbido por el gate de dedup), o en el outbox para el próximo arranque. El apagado MUST seguir drenando hasta `DRAIN_DEADLINE`, MUST NOT escribir `ingest-pending.jsonl` y MUST NOT descartar un save: lo que el worker no empezó queda en su fila.

La decisión de seguir drenando o dejar la cola es pura (`drain_step`, `crates/clawg-core/src/memory/ingest/worker.rs:239`; su variante `DrainStep::Spill` conserva el nombre de cuando el apagado volcaba a un archivo). `MemoryRuntime::shutdown` (`crates/clawg-core/src/runtime.rs:317`) espera al worker, y el daemon la llama antes de borrar su estado (`crates/clawg-cli/src/daemon/serve.rs:290`). Sólo un evento encolado sin fila (los caminos en proceso de tests y evaluación) puede quedar sin ingerir, y el apagado lo registra con un warn (`runtime.rs:345`).

Un save con fila que está en curso MUST mirar el plazo antes de insertar cada pedazo, salvo el primero que inserta cada toma (`pause_due`, `worker.rs:250`, pura, leída en `ingest_pieces`), porque el drenaje puede empezar después de tomarlo. Vencido, MUST detenerse con el progreso ya anotado (`IngestReport::paused`), MUST devolver el intento sin cambiar `last_error` (`outbox_pause`, `outbox.rs:371`), MUST NOT contestar al que espera (que ve `202 unconfirmed`) y MUST terminar como con un evento sin empezar; el próximo arranque retoma el save. La primera inserción de cada toma no se pausa: así una toma no tira entero el embed que pagó, un save de un solo pedazo termina, y un save largo avanza en cada arranque. Un evento sin fila termina siempre: retomarlo duplicaría lo guardado.

#### Escenario: embedder listo
- GIVEN el embedder cargado y 20 saves aceptados
- WHEN se hace un apagado ordenado
- THEN la base tiene las filas de los 20, el outbox está vacío y no existe `ingest-pending.jsonl`

#### Escenario: embedder sin cargar
- GIVEN el embedder sin cargar y 3 saves aceptados (uno retenido por `hold_for_embedder`)
- WHEN se hace un apagado ordenado
- THEN no existe `ingest-pending.jsonl` y el outbox tiene las 3 filas; al arrancar con el embedder listo se ingieren en orden

#### Escenario: vence el plazo
- GIVEN un embedder que tarda más que `DRAIN_DEADLINE` en procesar los saves encolados
- WHEN se hace un apagado ordenado
- THEN el save en curso termina su insert, y los que no empezaron quedan en el outbox

#### Escenario: un save largo al vencer el plazo
- GIVEN un save de 3 pedazos o más con los dos primeros guardados por una toma anterior, y un drenaje que vence mientras se embebe el resto
- WHEN el worker inserta el tercer pedazo y llega al cuarto
- THEN no lo inserta, la fila conserva su progreso y los intentos de antes de la toma
- AND otra ejecución termina el save con los mismos ids y el vínculo completo

**Tests:** `shutdown_ingests_every_queued_event_when_the_embedder_is_ready`, `shutdown_leaves_saves_held_for_the_embedder_in_the_outbox` y `shutdown_leaves_what_the_drain_deadline_left_unstarted_in_the_outbox` (`crates/clawg-core/tests/shutdown.rs`), más los unit de `drain_step` en `worker.rs` (`a_drain_keeps_ingesting_until_its_deadline` y `a_drain_without_an_embedder_spills_at_once`), y para la pausa `a_pause_is_due_once_the_drain_deadline_passes` y `a_drain_pauses_a_long_save_between_pieces` (`worker.rs`).

### Arranque: se ingiere lo pendiente antes que lo nuevo

Al arrancar, el worker (`ingest_worker_future`, `crates/clawg-core/src/runtime.rs:477`) MUST, en este orden:

1. importar `ingest-pending.jsonl` si existe (`import_spill`, `runtime.rs:520`): cada evento válido pasa a una fila, enmascarado, todos en una transacción con `synchronous = FULL` (`outbox_import`, `outbox.rs:281`); el archivo MUST borrarse sólo después del commit. Si no se pudo borrar, se avisa: una segunda importación la absorbe el dedup;
2. procesar las filas `pending` en orden de id antes que cualquier evento del canal (`outbox_pending`, `outbox.rs:486`; `Replay`, `worker.rs:183`).

Si no se puede leer el outbox, el worker lo registra y sigue con el canal: esas filas esperan al próximo arranque. Fuera de este arranque, el outbox sólo vuelve al worker por el reintento de un fallo pasajero y por `clawg outbox retry`.

#### Escenario: reinyección
- GIVEN dos saves aceptados que el apagado dejó en el outbox y un save nuevo, con el embedder listo
- WHEN arranca el worker
- THEN los 3 quedan en la base en ese orden y el outbox queda vacío

#### Escenario: proceso que murió
- GIVEN un save aceptado mientras el modelo cargaba y un proceso que terminó sin apagado ordenado
- WHEN se abre otro runtime sobre el mismo directorio con el embedder listo
- THEN la memoria queda en la base y el outbox vacío

**Tests:** `pending_rows_are_ingested_first_on_startup` y `a_save_accepted_while_the_model_loads_survives_a_process_that_dies` (`crates/clawg-core/tests/shutdown.rs`); `pending_rows_come_back_oldest_first_and_failed_ones_do_not` (`outbox.rs`, mod tests); con el binario y un kill duro, `a_save_accepted_before_a_hard_kill_is_stored_after_the_restart` (`crates/clawg-cli/tests/binary.rs`, ver [`specs/install`](../install/spec.md)).

### El volcado de una versión anterior

Una versión anterior al outbox escribía en un apagado ordenado los eventos sin ingerir en `ingest-pending.jsonl`. El volcado MUST seguir importándose al arrancar (arriba), con los mismos criterios de siempre: una línea que no se puede parsear MUST NOT bloquear las demás; se registra con un warn y se mueve a `<data>/ingest-pending.rejected.jsonl` (`REJECTED_FILE`, `crates/clawg-core/src/memory/ingest/spill.rs:15`), que nada borra. Si no se puede guardar en ese archivo, el volcado MUST NOT borrarse (`Spilled::file`, `spill.rs:23`), porque es la única copia de esas líneas; las líneas válidas ya están en el outbox, así que el próximo arranque las importa otra vez y el dedup las absorbe. El contenido de cada evento importado MUST enmascararse antes de entrar al outbox. `parse_lines` (`spill.rs:96`) es pura y `load` (`spill.rs:49`) lee el archivo y aparta lo ilegible; un evento escrito antes de `derived_from` MUST leerse con `derived_from` vacío ([`specs/synthesis`](../synthesis/spec.md)).

#### Escenario: volcado viejo
- GIVEN un `ingest-pending.jsonl` con dos eventos válidos (uno con un secreto) y una línea truncada
- WHEN arranca el worker
- THEN las dos memorias quedan en la base, la del secreto enmascarada, el archivo ya no existe y la línea truncada está en `ingest-pending.rejected.jsonl`

**Tests:** `an_old_spill_is_imported_masked_and_removed` (`crates/clawg-core/tests/shutdown.rs`), `imported_events_get_rows_of_their_own` (`outbox.rs`, mod tests), `spill_lines_round_trip_events_with_newlines_and_overrides` e `invalid_spill_lines_are_set_apart_and_the_valid_ones_keep_their_order` (`spill.rs`, mod tests). Que el archivo no se borre cuando lo ilegible no se pudo guardar no tiene test.

### Flush final del `AccessTracker`

En un apagado ordenado, el tracker MUST escribir el buffer pendiente antes de terminar, y el apagado MUST esperar a que termine (`AccessTracker::shutdown`, `crates/clawg-core/src/memory/retrieval/access.rs:134`). Lo mismo vale cuando se sueltan todos los `Sender`.

#### Escenario
- GIVEN un hit registrado con `record` hace menos de 30 s
- WHEN se hace un apagado ordenado
- THEN el `access_count` de esa fila subió en 1

**Tests:** `access_tracker_flushes_its_buffer_on_shutdown`, `access_tracker_flushes_its_buffer_when_every_sender_is_dropped` y `shutting_down_twice_is_harmless` (`access.rs`).

### Checkpoint al terminar

Después de drenar y del flush del tracker, el apagado SHOULD hacer `PRAGMA wal_checkpoint(TRUNCATE)` (`checkpoint`, `runtime.rs:454`). Un fallo del checkpoint MUST registrarse y MUST NOT impedir el resto del apagado.

#### Escenario
- GIVEN una base en WAL con escrituras recientes
- WHEN se hace un apagado ordenado
- THEN `memory.db-wal` no existe o mide 0 bytes, y una copia de `memory.db` sola contiene las escrituras

**Test:** `shutdown_checkpoints_the_wal_into_memory_db` (`crates/clawg-core/tests/shutdown.rs`).

### El daemon cierra `memory.db` antes de salir

Después de un apagado que terminó dentro de su tope (`shutdown` devuelve `true`), `clawg serve` MUST cerrar la conexión del store y esperar el cierre (`MemoryRuntime::close`, `crates/clawg-core/src/runtime.rs:363`; en `crates/clawg-cli/src/daemon/serve.rs:327`), así SQLite quita `memory.db-wal` y `memory.db-shm` antes de que termine el proceso. Sin cerrarla, el cierre corre en el hilo propio de la conexión cuando cae su último handle, y la salida del proceso puede cortarlo después de quitar el índice del WAL y antes de quitar el WAL: queda un `memory.db-wal` vacío, y `clawg doctor`, que con un WAL presente abre sin `immutable`, crea un `memory.db-shm` junto a un store parado. Después de un apagado que el tope cortó no se cierra: una llamada puede tener todavía la conexión y el cierre esperaría detrás de ella, fuera de todo tope. Un cierre que falla MUST registrarse y nada más; SQLite reproduce lo que quede al abrir.

#### Escenario
- GIVEN un runtime con un save recién guardado
- WHEN se apaga y se cierra, con el runtime todavía vivo
- THEN no hay `memory.db-wal` ni `memory.db-shm` junto al store

**Tests:** `closing_after_the_shutdown_leaves_no_wal_beside_the_store` (`crates/clawg-core/tests/shutdown.rs`); `doctor_reads_a_running_daemons_store_without_changing_it` (`crates/clawg-cli/tests/binary.rs`), que fallaba de forma intermitente en Linux por el `-wal` vacío.

### SIGTERM es un apagado ordenado

En Unix el daemon MUST tratar SIGTERM como Ctrl-C (`shutdown_signal` y `terminated`, `crates/clawg-cli/src/daemon/serve.rs`): el mismo camino que `POST /v1/shutdown`, `daemon.json` y `token` borrados al salir y código de salida 0. Si no puede instalar el manejador, MUST registrarlo y seguir sirviendo. En Windows no se atiende ningún evento de consola ni de apagado: que un daemon lanzado sin consola los reciba no está verificado.

#### Escenario
- GIVEN un daemon corriendo
- WHEN recibe SIGTERM
- THEN sale con 0, no quedan `daemon.json` ni `token`, y el log dice que hizo el checkpoint

**Test:** `sigterm_stops_the_daemon_in_order` (`crates/clawg-cli/tests/binary.rs`, `#[cfg(unix)]`).

### Cada fase del apagado tiene tope

Un apagado ordenado tiene cuatro fases, más una con un trabajo de importación activo, y cada una MUST tener su tope en el código que la espera:

| Fase | Tope | Dónde | Al vencer |
|---|---|---|---|
| Las peticiones en vuelo | `HTTP_GRACE`, 3 s después de la señal | `within_grace`, `serve.rs` | el servidor se abandona y se registra un warn |
| Un trabajo de importación activo | `HTTP_GRACE`, dentro de la misma ventana que las peticiones | el registro de trabajos (`ImportJobs`, `crates/clawg-cli/src/daemon/imports.rs`) | la tarea se aborta y el trabajo queda `interrupted` (IJ18, abajo) |
| El drenaje | `DRAIN_DEADLINE`, 10 s | el worker de ingest | lo no empezado queda en el outbox |
| El save en curso, el flush de accesos, el fin del mantenimiento y el checkpoint | `AFTER_DRAIN`, 7 s después del plazo de drenaje (`crates/clawg-core/src/runtime.rs`) | `shutdown_by` | se aborta el mantenimiento, se registra un warn y no se hace el checkpoint: el save en curso queda en su fila y el WAL se repite al abrir |
| Las tareas bloqueantes que el proceso espera, una carga del modelo incluida | `RUNTIME_TEARDOWN`, 2 s | `shutdown_timeout` en `main.rs`, sólo para `clawg serve` | se abandonan y el proceso sale |

En operación normal, sin señal, ninguna petición tiene tope por esto: un backup largo no se corta. Una petición cortada se ve como conexión cerrada; un save ya tiene su fila, y un snapshot sólo toma su nombre final al terminar (`snapshot_into`, `crates/clawg-core/src/memory/store/backup.rs:313-321`). `AFTER_DRAIN` cubre los 5 s que el checkpoint puede esperar en el busy handler de rusqlite si otro proceso tiene una lectura en curso.

#### Escenario: una petición que no termina
- GIVEN un servidor con una petición en vuelo que no termina
- WHEN llega la señal de apagado
- THEN el servidor se abandona `HTTP_GRACE` después y el apagado sigue

#### Escenario: un worker que no termina
- GIVEN un worker de ingest que no termina
- WHEN el runtime se apaga con un plazo de drenaje
- THEN el apagado vuelve a lo sumo `AFTER_DRAIN` después de ese plazo

#### Escenario: una carga del modelo que no vuelve
- GIVEN un daemon cuya carga del modelo bloquea su hilo y no vuelve
- WHEN corre `clawg stop`
- THEN sale con 0 y el proceso del daemon terminó

**Tests:** `a_server_that_does_not_finish_is_left_after_the_grace`, `a_server_that_finishes_in_time_gives_its_result` y `without_a_shutdown_the_server_has_no_deadline` (`serve.rs`, tiempo pausado); `shutdown_gives_up_on_a_worker_that_never_ends` (`crates/clawg-core/tests/shutdown.rs`, tiempo pausado); `stop_ends_a_daemon_whose_model_load_never_returns` (`binary.rs`, con `CLAWG_TEST_EMBEDDER=blocked`, cuya carga no vuelve).

### IJ18. El apagado con un trabajo de importación activo

Con un trabajo activo, el apagado MUST levantar la señal con causa apagado en el momento en que se observa la orden de parar (`crates/clawg-cli/src/daemon/serve.rs`, que cierra el registro con `close`) y MUST esperar al trabajo junto a los servidores, dentro de la misma ventana de `HTTP_GRACE` que `within_grace` cuenta desde esa orden (el trabajo es el tercer futuro de su `try_join!`, por `ImportJobs::settled`). Si la ventana se agota con el trabajo vivo, el registro MUST abortar su tarea y marcarlo `interrupted` con `abandoned: true` y `stopped_in` en el paso que corría: `interrupted` no afirma que nada se confirmó, dice que el proceso se fue antes de que el trabajo informara su final, y `abandoned` nombra que la llamada que ese paso ya había mandado puede haberse confirmado después (`memory_import` es el registro); una línea de log lo dice. Un trabajo parado por el apagado antes de la gracia (la señal con causa apagado, sin aborto) termina `interrupted` sin `abandoned`. Después siguen, sin cambios, `store_probe.abort`, `writer.close`, `runtime.shutdown` y `runtime.close`; abandonado el trabajo, MUST NOT mandarse nada más a la conexión, y la llamada que el trabajo ya mandó (un lote de escritura confirma notas enteras) termina antes del drenaje y del cierre. La suma `HTTP_GRACE + METRICS_CLOSE + DRAIN_DEADLINE + AFTER_DRAIN + RUNTIME_TEARDOWN` MUST NOT ganar ningún término (`crates/clawg-cli/src/stop.rs`). Como `serve::run` no corre en pruebas, parar, esperar y abandonar MUST ser funciones del registro de trabajos, probadas sin él.

#### Escenario: el lote de embedding que no vuelve
- GIVEN un trabajo en `embedding` cuyo lote no vuelve y el tiempo pausado
- WHEN llega la orden de apagado
- THEN el trabajo queda `interrupted` dentro de `HTTP_GRACE`, sin filas nuevas ni snapshot

#### Escenario: el aborto se nombra
- GIVEN un trabajo en `embedding` cuyo lote no vuelve y una gracia que vence
- WHEN el registro lo abandona
- THEN su vista es `interrupted` con `abandoned: true` y `stopped_in: embed`

#### Escenario: el apagado en writing
- GIVEN un trabajo en `writing` con varias notas
- WHEN llega la orden de apagado
- THEN queda `interrupted` con notas enteras, `finished_at` nulo, y tras abandonarlo no se manda nada a la conexión

**Tests:** `shutdown_stops_a_job_in_embedding_within_the_grace`, `shutdown_stops_a_job_in_writing_between_whole_notes` y `an_abandoned_job_sends_nothing_to_the_connection` (en `mod tests` de `crates/clawg-cli/src/daemon/api/portability.rs`, que arma un `AppCtx`; la segunda con tiempo real y la tercera con tiempo pausado, porque con el reloj pausado `HTTP_GRACE` vence mientras el lote está en el hilo de la conexión), más `an_abandoned_job_is_interrupted_and_named` (unidad del registro, `crates/clawg-cli/src/daemon/imports.rs`: `abandon` deja `abandoned: true` y el paso) y `a_finish_after_abandon_changes_nothing`. **Guarda:** `every_phase_of_a_shutdown_fits_inside_the_stop_timeout` (`crates/clawg-cli/src/stop.rs`) sigue verde sin cambios. Los embedders `stalled` y `blocked` no sirven para esta prueba: nunca llenan la celda del modelo y una importación real sin modelo es `503` antes del `202`; el embedder de prueba del registro es uno que retiene el lote.

**Riesgo señalado:** abortar durante `snapshot` o `linking` marca `interrupted` un trabajo cuya última llamada igual puede confirmarse antes del cierre (el `links` es una transacción); el estado queda en el proceso que muere, y lo que vale es `memory_import`.

### Las fases caben en `STOP_TIMEOUT`

`HTTP_GRACE + DRAIN_DEADLINE + AFTER_DRAIN + RUNTIME_TEARDOWN` más 5 s de holgura MUST NOT superar `STOP_TIMEOUT` (`crates/clawg-cli/src/stop.rs`). Hoy son 3 + 10 + 7 + 2 = 22 s, más 5 s, contra 30 s. El doc de `STOP_TIMEOUT` MUST nombrar las fases. Ningún valor está medido: son topes, y un apagado sin nada en curso termina en menos de un segundo.

**Test:** `every_phase_of_a_shutdown_fits_inside_the_stop_timeout` (`stop.rs`).

## Directorio de datos

### Sin home no hay directorio de datos

Si no se puede resolver el home, la resolución MUST devolver un error tipado que lo diga (`PathsError`, `crates/clawg-core/src/paths.rs:149`), y MUST NOT usar el directorio actual. `clawg serve`, `clawg mcp`, `clawg status` y `clawg stop` MUST terminar con ese mensaje y sin crear ningún archivo.

La resolución es una función pura que recibe el home (`data_dir_in`, `paths.rs:159`), para no depender del entorno. En un build de test, el home puede venir de `CLAWG_TEST_HOME` ([`specs/install`](../install/spec.md)); el binario que se entrega usa siempre el del sistema.

#### Escenario
- GIVEN un resolvedor de home que devuelve `None`
- WHEN se calcula el directorio de datos
- THEN el resultado es `Err` y el mensaje nombra el home

**Tests:** `data_dir_without_a_home_is_an_error` y `data_dir_in_a_home_is_the_profile_directory_under_it` (`paths.rs`).

## Migraciones

### Migraciones atómicas

Las migraciones pendientes de un arranque MUST aplicarse en una sola transacción junto con sus filas de historial (`configured`, `crates/clawg-core/src/memory/store/db.rs:403`, con `set_grouped(true)`). Si una falla, la base MUST quedar como estaba antes del arranque.

#### Escenario: fallo a mitad
- GIVEN una base vacía y la lista V1–V8 más una V9 cuyo SQL falla
- WHEN se migra con la configuración de producción
- THEN no existe la tabla `memory` ni ninguna fila en `refinery_schema_history`

#### Escenario: base existente
- GIVEN una base migrada a V8 por el runner sin agrupar, con filas
- WHEN se abre con el runner agrupado
- THEN no se aplica nada y las filas siguen igual

**Tests:** `a_failing_migration_rolls_back_every_migration_of_its_run` y `a_v8_database_opens_unchanged_under_grouped_migrations` (`db.rs`).

### Checksums fijados

Los checksums de las migraciones publicadas (hoy V1–V35) MUST coincidir con una lista fija en el código (`PINNED`, `crates/clawg-core/src/memory/store/migrations.rs:44`). Cambiar una migración publicada MUST romper un test. Una migración nueva agrega su fila a la lista en el mismo commit.

**Test:** `published_migration_checksums_are_pinned` (`migrations.rs`).

### Una base de la versión anterior abre con el outbox vacío

Una base en V13 MUST abrir con V14 con cada fila idéntica (`memory`, `memory_piece` y `project` incluidas) y el outbox vacío: los saves aceptados vivían sólo en memoria antes de esta tabla, y no hay nada que traspasar.

#### Escenario
- GIVEN una base migrada hasta V13, con memorias, un vínculo de piezas y un proyecto
- WHEN se aplica V14
- THEN cada fila es igual a la de antes y `ingest_outbox` tiene 0 filas

**Test:** `a_database_from_the_previous_version_opens_with_an_empty_outbox` (`db.rs`). Llama a `run_migrations` directo, así que el snapshot `pre-migration` de la apertura lo cubre la regla general de «Snapshot antes de migrar».

### Una base en V14 abre con sus disputas como pares

V15 (`crates/clawg-core/migrations/V15__memory_conflict.sql`) agrega la tabla `memory_conflict` y no toca ninguna columna de `memory`. Una base en V14 MUST abrir con V15 con cada fila de `memory` igual (estado, `disputed_against`, contenido) y con un par `escalated` por cada id de cada `disputed_against`; un `disputed_against` que no es JSON válido MUST NOT impedir la migración ([`specs/disputes`](../disputes/spec.md), «Datos de la versión anterior»). Un binario anterior a V15 rechaza la base migrada con `SchemaNewer` («Verificación del esquema antes de migrar»): la vuelta atrás es el snapshot `pre-migration`.

**Test:** `a_database_with_disputes_opens_with_escalated_pairs` (`db.rs`).

### Una base en V15 abre con sus filas sin clave

V16 (`crates/clawg-core/migrations/V16__topic_key.sql`) agrega `memory.topic_key` (TEXT, nullable) y el índice parcial `idx_memory_topic` sobre `(agent_id, COALESCE(project_id, ''), topic_key)` para las filas no borradas con clave. El índice no es único: las piezas de un save comparten la clave, y la unicidad de lo vivo la mantienen el worker y `restore` ([`specs/ingest`](../ingest/spec.md), «Un save con clave reemplaza la fila viva de su clave»). El `COALESCE` es el de `idx_memory_dedup`, porque `project_id` es nullable y SQLite trata un NULL como distinto de otro.

Una base en V15 MUST abrir con V16 con cada fila de `memory` igual y con `topic_key = NULL`, y con los pares de `memory_conflict`, los vínculos de `memory_piece` y el índice de texto como estaban. La migración MUST NOT cambiar ninguna fila. Un binario anterior a V16 rechaza la base migrada con `SchemaNewer` («Verificación del esquema antes de migrar»): la vuelta atrás es el snapshot `pre-migration`.

#### Escenario
- GIVEN una base en V15 con filas, una de ellas `superseded`, piezas vinculadas, un par y el índice de texto
- WHEN se abre con la versión nueva
- THEN cada fila queda igual y con `topic_key = NULL`, y los pares, los vínculos y el índice de texto siguen iguales

**Tests:** `a_database_from_before_topic_keys_opens_unchanged` (`db.rs`), que siembra V15 con SQL directo; el checksum de V16 en `published_migration_checksums_are_pinned` (`migrations.rs`). La primera llama a `run_migrations` directo, así que el snapshot `pre-migration` de la apertura lo cubre la regla general de «Snapshot antes de migrar».

### Una base en V16 abre con sus causas de reemplazo

V17 (`crates/clawg-core/migrations/V17__revival.sql`) agrega a `memory` la columna `supersede_cause` (`revision` | `verdict`, nullable) y la columna `revived_from` (INTEGER, nullable), con el índice parcial `idx_memory_revived` sobre las no nulas. Después completa `supersede_cause` de cada fila `superseded` que tiene `superseded_by`: `revision` cuando su reemplazante es del mismo agente, del mismo proyecto (`COALESCE`), tiene la misma `topic_key` no nula y ningún par de `memory_conflict` entre las dos está juzgado `supersedes`; `verdict` en cualquier otro caso. Antes de V16 sólo un veredicto reemplazaba, y desde V16 una revisión no escribe par, así que un par `supersedes` juzgado sólo puede venir de un veredicto. Ninguna otra columna cambia, y `revived_from` queda `NULL` en todas las filas.

Una base en V16 MUST abrir con V17 con cada fila igual, salvo `supersede_cause`, y con esa causa completada según la regla de arriba; los pares, los vínculos y el índice de texto MUST seguir como estaban.

#### Escenario
- GIVEN una base en V16 con una revisión por clave, un veredicto `supersedes` entre dos filas sin clave, una revisión deshecha por un veredicto (misma clave, par `supersedes` juzgado), piezas, pares e índice de texto
- WHEN se abre con la versión nueva
- THEN la revisión queda `revision`, los dos veredictos `verdict`, la revisión deshecha `verdict`, y las demás filas sin causa ni `revived_from`

**Tests:** `a_database_from_before_revivals_opens_with_its_supersede_causes` (`crates/clawg-core/src/memory/store/db.rs:1161`), que siembra V16 con SQL directo; el checksum de V17 en `published_migration_checksums_are_pinned` (`migrations.rs`). Que `clawg update` aplique V17 sobre una base en V16 con revisiones y veredictos, y que el daemon nuevo actúe según esas causas, está en [`specs/self-update`](../self-update/spec.md), S10, «Escenario: migración pendiente sobre filas sin causa de reemplazo».

#### Vuelta atrás de V17

Un binario anterior a V17 MUST NOT abrir una base en V17: la rechaza sin tocarla con `SchemaNewer`, que nombra `clawg restore` («Verificación del esquema antes de migrar»). La vuelta atrás es la copia `pre-migration` que se escribió antes de V17. Quitar V17 a mano (`DROP INDEX idx_memory_revived; ALTER TABLE memory DROP COLUMN revived_from; ALTER TABLE memory DROP COLUMN supersede_cause; DELETE FROM refinery_schema_history WHERE version = 17;`) deja al binario anterior con las filas vivas que un borrado revivió, que es lo que ve de cualquier fila viva.

#### Bases de la versión anterior con borrados de la vigente

Una base escrita por una versión anterior a V17 puede tener una versión reemplazada por una fila borrada, de la misma clave, porque el borrado de la vigente no la revivía. La migración escribe `revision` en esa fila (su reemplazante tiene la clave), y no la revive: el primer paso de mantenimiento la trae de vuelta, `STARTUP_DELAY` después de arrancar el daemon (`crates/clawg-core/src/memory/upkeep/maintenance.rs:25`). Esto se acepta como está diseñado: el efecto queda sólo en el log del daemon (`maintenance: brought back N rows ...`), `clawg update` no lo informa, y restaurar la fila borrada la vuelve a reemplazar. Ver [`specs/restore`](../restore/spec.md), «Filas de una versión anterior a V17».

### Una base en V17 abre con los índices de las sentencias de sesión

V18 (`crates/clawg-core/migrations/V18__session_indexes.sql`) sólo toca índices de `memory`: crea `idx_memory_session_summary` sobre `(project_id, created_at DESC)` para los `session_summary` no borrados, que lee LAST SESSION, e `idx_memory_agent_created` sobre `(agent_id, created_at DESC)` para las filas no borradas, que lee RECENT ([`specs/retrieval`](../retrieval/spec.md), «Las sentencias de sesión leen por índice»), y reconstruye `idx_memory_dedup` como `(agent_id, COALESCE(project_id, ''), content_hash, created_at)` con el mismo predicado parcial. El índice del agente entrega las filas de `agent_id = ?` por `created_at`, y sin el sello en el de dedup el planificador lo elegía para las búsquedas de dedup (`ORDER BY created_at ASC LIMIT 1`): cada guardado habría recorrido las filas vivas del agente. Con el sello, esas búsquedas (`REINFORCE_LOOKUP_SQL`, `crates/clawg-core/src/memory/ingest/store_insert.rs:191`; `TWIN_SQL` del import; `RESTORE_TWIN` del undelete) llegan por el índice de dedup sin ordenar. Ningún predicado nombra `status`: un índice parcial sólo sirve a una sentencia cuyo `WHERE` implica el del índice, y eso ataría el índice al texto de los estados. V20 le cambia las columnas a `idx_memory_dedup` y V25 le quita el predicado (abajo).

Una base en V17 MUST abrir con V18 con cada fila igual y con los tres índices. La migración MUST NOT cambiar ninguna fila.

#### Escenario
- GIVEN un `memory.db` migrado hasta V17 con una fila
- WHEN `MemoryStore::open` lo abre
- THEN la fila sigue y `sqlite_master` tiene `idx_memory_session_summary` e `idx_memory_agent_created` sobre `memory`

#### Escenario: el dedup sigue en su índice
- GIVEN un store migrado
- WHEN se pide el plan de `REINFORCE_LOOKUP_SQL`
- THEN nombra `idx_memory_dedup` y ninguna línea nombra `TEMP B-TREE`

**Tests:** `a_store_from_before_the_session_indexes_keeps_its_rows_and_gains_them` (`crates/clawg-core/src/memory/store/db.rs:1329`), que abre con `MemoryStore::open`, así que pasa también por el snapshot `pre-migration`; `reinforce_lookup_uses_dedup_index` (`store_insert.rs:2165`); el checksum de V18 en `published_migration_checksums_are_pinned` (`migrations.rs`).

#### Vuelta atrás de V18

Un binario anterior a V18 MUST NOT abrir una base en V18: la rechaza sin tocarla con `SchemaNewer` («Verificación del esquema antes de migrar»). La vuelta atrás es la copia `pre-migration` que se escribió antes de V18, que `clawg update` restaura sola si el binario viejo se niega ([`specs/self-update`](../self-update/spec.md)). Quitar V18 a mano no pierde ninguna fila: `DROP INDEX idx_memory_session_summary; DROP INDEX idx_memory_agent_created; DROP INDEX idx_memory_dedup; CREATE INDEX idx_memory_dedup ON memory (agent_id, COALESCE(project_id, ''), content_hash) WHERE deleted_at IS NULL AND content_hash IS NOT NULL; DELETE FROM refinery_schema_history WHERE version = 18;`.

### Una base en V19 abre con los índices por proyecto

V20 (`crates/clawg-core/migrations/V20__project_scoped_indexes.sql`) sólo toca índices de `memory`: reconstruye `idx_memory_dedup` como `(COALESCE(project_id, ''), content_hash, created_at)` e `idx_memory_topic` como `(COALESCE(project_id, ''), topic_key)`, con los mismos predicados parciales. La dedup y la clave de tema comparan un save con su proyecto, de cualquier autor ([`specs/ingest`](../ingest/spec.md)), y ninguna búsqueda trae ya una igualdad sobre `agent_id`, con la que empezaban los dos. El autor queda como filtro residual del alcance del que guarda (`reach_predicate!`): el índice lleva a las filas del proyecto con ese hash o esa clave, que son pocas. Usan el de dedup `REINFORCE_LOOKUP_SQL` (refuerzo y `insert_unless_twin`), `RESTORE_TWIN` y `TWIN_SQL` del import; el de la clave, `SCOPE_ROWS_SQL` (`crates/clawg-core/src/memory/revision/topic.rs`), `RESTORE_TOPIC_HOLDER`, `KEY_HELD_SQL` y `TOPIC_HOLDERS_SQL`. V25 le quita el predicado a `idx_memory_dedup` y le deja estas columnas; `idx_memory_topic` sigue parcial.

Una base en V19 MUST abrir con V20 con cada fila igual, con `synthesis_review` igual y con los dos índices nuevos. La migración MUST NOT cambiar ninguna fila. Lo que las reglas por agente dejaban convivir (dos titulares de una clave o dos filas con un mismo texto en un proyecto, de agentes distintos) sigue vivo y alcanzable: el doctor lo marca ([`specs/doctor`](../doctor/spec.md)) y el próximo save con esa clave reemplaza a los dos.

#### Escenario
- GIVEN un `memory.db` migrado hasta V19 con dos agentes que tienen viva la misma clave en un proyecto, dos filas vivas de un mismo texto de agentes distintos, una fila sin autor y una `synthesis_review` de un agente
- WHEN `MemoryStore::open` lo abre
- THEN cada fila sigue igual y `active`, la revisión sigue, hay un snapshot `pre-migration`, y `sqlite_master` tiene los dos índices sobre `COALESCE(project_id, '')`

#### Escenario: las búsquedas usan los índices
- GIVEN un store migrado
- WHEN se pide el plan de `REINFORCE_LOOKUP_SQL` y el de `SCOPE_ROWS_SQL`
- THEN nombran `idx_memory_dedup` (sin `TEMP B-TREE`) e `idx_memory_topic`

**Tests:** `a_store_from_before_project_scoped_rules_keeps_its_rows` (`crates/clawg-core/src/memory/store/db.rs`), que abre con `MemoryStore::open`; `reinforce_lookup_uses_dedup_index` (`store_insert.rs`); `the_scope_lookup_uses_the_topic_index` (`topic.rs`); `a_keyed_save_replaces_every_holder_of_its_project` (`worker.rs`); el checksum de V20 en `published_migration_checksums_are_pinned` (`migrations.rs`).

#### Vuelta atrás de V20

Un binario anterior a V20 MUST NOT abrir una base en V20: la rechaza sin tocarla con `SchemaNewer`. La vuelta atrás es la copia `pre-migration` que se escribió antes de V20, que `clawg update` restaura sola si el binario viejo se niega ([`specs/self-update`](../self-update/spec.md)). Quitar V20 a mano no pierde ninguna fila: `DROP INDEX idx_memory_dedup; CREATE INDEX idx_memory_dedup ON memory (agent_id, COALESCE(project_id, ''), content_hash, created_at) WHERE deleted_at IS NULL AND content_hash IS NOT NULL; DROP INDEX idx_memory_topic; CREATE INDEX idx_memory_topic ON memory (agent_id, COALESCE(project_id, ''), topic_key) WHERE deleted_at IS NULL AND topic_key IS NOT NULL; DELETE FROM refinery_schema_history WHERE version = 20;`. Lo que las reglas por proyecto hicieron mientras tanto (una fila reforzada por otro agente, una versión reemplazada por la clave de otro agente) queda: son filas y estados que la versión anterior sabe leer.

### IL2. Una base en V24 abre con el índice de dedup entero

V25 (`crates/clawg-core/migrations/V25__dedup_index_all_rows.sql`) MUST sólo reconstruir `idx_memory_dedup` como `(COALESCE(project_id, ''), content_hash, created_at)`, sin `WHERE`, y MUST NOT cambiar ninguna fila. El índice MUST tener una entrada por cada fila, también por las borradas y por las que no tienen `content_hash`. La importación pregunta si una fila de un agente, un proyecto, un texto y una fecha ya está, borrada o no (`PRESENT_SQL`, [`specs/portability`](../portability/spec.md) IL1), así que esa búsqueda no lleva término `deleted_at`; con el predicado de V20 el índice no le servía y recorría `memory` por cada fila del archivo. Filas sin hash casi no hay, porque V6 se lo calculó a toda fila con texto (`crates/clawg-core/migrations/V6__content_hash.sql:7`), y las borradas son una minoría.

Una base en V24 MUST abrir con V25 con cada fila tal como estaba, después de la copia `pre-migration` que se escribe antes de toda migración.

#### Escenario
- GIVEN un `memory.db` migrado hasta V24, con una fila viva, una borrada y otra sin `content_hash`
- WHEN `MemoryStore::open` lo abre
- THEN las tres filas siguen con las mismas columnas
- AND el `sql` de `idx_memory_dedup` en `sqlite_master` tiene la misma lista de columnas y no lleva `WHERE`
- AND una consulta `INDEXED BY idx_memory_dedup` encuentra la fila borrada por su proyecto, su hash y su fecha
- AND en `backups` hay una copia `pre-migration`

**Tests:** `a_store_from_before_the_unfiltered_dedup_index_keeps_its_rows` (`crates/clawg-core/src/memory/store/db.rs`), que abre con `MemoryStore::open`; el checksum de V25 en `published_migration_checksums_are_pinned` (`migrations.rs`); `a_v8_database_opens_unchanged_under_grouped_migrations`, `idempotent_migrations_second_open` y `e2e_store_smoke` (`db.rs`), que cuentan todas las migraciones.

#### Vuelta atrás de V25

Un binario anterior a V25 MUST NOT abrir una base en V25: la rechaza sin tocarla con `SchemaNewer`. La vuelta atrás es la copia `pre-migration` que se escribió antes de V25, que `clawg update` restaura sola si el binario viejo se niega ([`specs/self-update`](../self-update/spec.md)). Quitar V25 a mano no pierde ninguna fila, y la importación vuelve a recorrer `memory` por cada fila: `DROP INDEX idx_memory_dedup; CREATE INDEX idx_memory_dedup ON memory (COALESCE(project_id, ''), content_hash, created_at) WHERE deleted_at IS NULL AND content_hash IS NOT NULL; DELETE FROM refinery_schema_history WHERE version = 25;`.

### IL3. Las búsquedas del texto vivo y de la clave no cambian de índice

`REINFORCE_LOOKUP_SQL` (`crates/clawg-core/src/memory/ingest/store_insert.rs`) MUST seguir llegando por `idx_memory_dedup` sin ninguna línea `TEMP B-TREE`. `SCOPE_ROWS_SQL` (`crates/clawg-core/src/memory/revision/topic.rs`) y `TOPIC_HOLDERS_SQL` del import MUST seguir llegando por `idx_memory_topic`, aunque `idx_memory_dedup`, ya sin predicado, también sirva a cualquier consulta con una igualdad sobre `COALESCE(project_id, '')`. Las entradas de filas borradas que ahora tiene el índice se descartan como filtro residual: ninguna de estas consultas MUST devolver otra fila que la que devolvía con el índice parcial.

#### Escenario
- GIVEN un store migrado
- WHEN se pide el plan de `REINFORCE_LOOKUP_SQL`, de `SCOPE_ROWS_SQL` y de `TOPIC_HOLDERS_SQL`
- THEN el primero nombra `idx_memory_dedup` sin `TEMP B-TREE`, y los otros dos nombran `idx_memory_topic`

**Tests:** `reinforce_lookup_uses_dedup_index` (`store_insert.rs`) y `the_scope_lookup_uses_the_topic_index` (`topic.rs`), que V25 no cambió; `TOPIC_HOLDERS_SQL` en `the_import_lookups_seek_an_index` (`crates/clawg-core/src/memory/portability/import.rs`).

### Verificación del esquema antes de migrar

La decisión es pura (`schema_plan`, `backup.rs:93`). `MemoryStore::open` MUST calcularla antes de cualquier pragma y antes del runner (`check_schema`, `crates/clawg-core/src/memory/store/db.rs:418`, llamada en `db.rs:186`). Con `Newer` o `Diverged`, `open` MUST devolver `MemoryError::SchemaNewer` o `MemoryError::SchemaDiverged` (`crates/clawg-core/src/memory/store/error.rs:58` y `:64`) y MUST NOT escribir nada en `memory.db`. Los mensajes MUST decir las versiones, que nada cambió, y qué hacer: instalar la versión que la escribió o `clawg restore` de un backup anterior.

#### Escenario: base más nueva
- GIVEN una base en la última versión del binario, N (hoy V35), con una fila N + 1 agregada en `refinery_schema_history`
- WHEN se abre
- THEN el error es `SchemaNewer { db: N + 1, binary: N }`, nombra `clawg restore`, y `memory.db` es byte a byte igual

#### Escenario: checksum divergente
- GIVEN una base al día con el checksum de V3 cambiado
- THEN el error es `SchemaDiverged { version: 3 }` y la base no cambió

**Tests:** `schema_plan_covers_every_history_shape`, `a_divergence_the_binary_knows_about_wins_over_newer` y `history_order_does_not_matter` (`backup.rs`); `a_newer_database_is_refused_untouched` y `a_diverged_database_is_refused_untouched` (`db.rs`).

### Snapshot antes de migrar

Con plan `Pending`, `open` MUST hacer un snapshot `pre-migration` antes de aplicar la primera migración pendiente (`db.rs:220`). Si falla, MUST devolver `MemoryError::Backup` y MUST NOT migrar. Con `Fresh` y `UpToDate` MUST NOT hacer snapshot.

#### Escenario
- GIVEN una base migrada hasta V7, con filas
- WHEN se abre con el binario actual
- THEN `backups/` tiene un snapshot `pre-migration` en V7 con esas filas, y la base quedó en la última versión

**Tests:** `opening_an_older_database_snapshots_it_before_migrating`, `opening_a_current_database_takes_no_snapshot`, `a_new_database_takes_no_snapshot` y `a_failed_snapshot_stops_the_migration` (`db.rs`).

## Contrato de embedding y pooling

### El modelo se carga con pooling mean

`E5Embedder` (`crates/clawg-core/src/memory/embedding/embedder.rs:423`) MUST embeber con pooling mean, el del entrenamiento de multilingual-e5-small: la media de los estados ocultos sobre la máscara de atención y después L2 (`pool_and_normalize`, `embedder.rs:303`). Con el token CLS, todos los pasajes de un corpus quedaban a 0,90–0,91 de coseno de cualquier pregunta. La inferencia la arma clawg sobre ONNX Runtime; las reglas de la ventana, el relleno y la salida están en «Los mismos vectores que fastembed», abajo.

El id del modelo en el contrato de embedding MUST ser `multilingual-e5-small/mean` (`E5_MODEL_ID`, `embedder.rs:135`). El id anterior, `multilingual-e5-small` (`LEGACY_CLS_MODEL_ID`, `embedder.rs:141`), nombra los vectores CLS: el archivo del modelo es el mismo, el espacio no. El contrato no tiene una columna de pooling; el id es lo que distingue espacios, y el índice de documentación de los proyectos, que guarda el `model_id` de cada doc, se reindexa solo cuando cambia ([`specs/project-docs`](../project-docs/spec.md)).

**Tests:** `mean_pooling_matches_fastembeds_formula_bit_for_bit` y `the_model_id_names_its_pooling_apart_from_the_cls_vectors_of_before` en `embedder.rs`.

### RM4. El contrato de embedding lo fija un test

Un test MUST fijar juntos `E5_MODEL_ID` (`embedder.rs:135`), los dos prefijos (`"query: "` en ambos, `embedder.rs:109` y `:130`), `EMBED_MAX_TOKENS` (`embedder.rs:179`), `EMBEDDING_DIM` (`crates/clawg-core/src/memory/domain/vector.rs:8`), el pooling que el id nombra (el sufijo `/mean` y los bits de `pool_and_normalize`, `embedder.rs:303`, sobre una entrada fija) y los SHA-256 fijados del modelo y del tokenizer (`MODEL_SHA256`, `TOKENIZER_JSON_SHA256` y los demás, `model_download.rs:63-71`). Cuando cambia cualquiera, el test MUST fallar con un mensaje que pregunta si `E5_MODEL_ID` tiene que subir.

#### Escenario: un prefijo cambia
- GIVEN el contrato fijado por el test
- WHEN un prefijo, el tope de tokens, la dimensión, un SHA-256 o el id cambian
- THEN el test falla y pide revisar si `E5_MODEL_ID` sube

**Tests:** `the_embedding_contract_is_pinned` (`embedder.rs`).

### Re-embebido de un store CLS al arrancar

Al arrancar, después de cargar el modelo y dentro del bootstrap del embedder, el daemon verifica el contrato (`verify_or_reembed`, `crates/clawg-core/src/memory/upkeep/bootstrap.rs:550`, cableado por `contract_verifier`, `bootstrap.rs:259`, en `production_deps`, `bootstrap.rs:289`, que `serve_deps`, `bootstrap.rs:414`, entrega al daemon en `crates/clawg-cli/src/daemon/serve.rs:133`). Si el contrato guardado tiene `LEGACY_CLS_MODEL_ID` y el embedder cargado tiene `E5_MODEL_ID`, con la misma dimensión y los mismos prefijos (`is_pooling_upgrade`, `bootstrap.rs:536`, pura), MUST:

1. escribir un snapshot `pre-reembed` en `<data>/backups`; si falla, no re-embebe, y el intento termina como un fallo de verificación, que se reintenta con la espera de siempre ([`specs/ingest`](../ingest/spec.md), «Reintento del bootstrap»);
2. re-embeber `memory` con el embedder cargado (`reembed_all` en modo `ReInfer`, `crates/clawg-core/src/memory/upkeep/maintenance.rs:507`; desde V32 es la única tabla, RL4);
3. habilitar la memoria sólo si el re-embebido terminó sin fallas, que es cuando `reembed_all` escribe el contrato nuevo. Si no, el contrato queda como estaba, la memoria sigue deshabilitada y el estado es el de un contrato que no coincide: ese bootstrap no se reintenta, pero el próximo arranque vuelve a empezar, y las filas ya hechas dan los mismos bytes.

Mientras el snapshot y el re-embebido corren, el estado del embedder MUST ser `loading`: el bootstrap publica `loading` antes de empezar y `ready` sólo cuando el embedder entró a su celda. Un save de ese lapso espera en la cola como con cualquier carga ([`specs/ingest`](../ingest/spec.md), «Embedder cargando»).

Cualquier otro contrato que no coincide (otro modelo, otra dimensión, otros prefijos, o el mismo CLS con un embedder que no es el mean) MUST seguir siendo la parada de siempre: memoria deshabilitada, sin snapshot y sin re-embeber.

#### Escenario: un store de vectores CLS
- GIVEN un store con contrato `multilingual-e5-small`, dim 384, y una memoria
- WHEN arranca con el embedder mean
- THEN queda un snapshot `…-pre-reembed.db`, el contrato pasa a `multilingual-e5-small/mean` y la verificación da `Match`

#### Escenario: otro modelo
- GIVEN un store con contrato de otro modelo
- WHEN arranca con el embedder mean
- THEN no hay snapshot, el contrato no cambia y la verificación da `Mismatch`

#### Escenario: un store que ya coincide
- GIVEN un store con contrato `multilingual-e5-small/mean`
- WHEN arranca con el embedder mean
- THEN no hay snapshot ni re-embebido

**Tests:** `only_the_cls_vectors_of_the_same_model_are_a_pooling_upgrade`, `cls_vectors_are_snapshotted_then_reembedded_by_mean`, `any_other_mismatch_is_left_as_it_is` y `a_store_that_matches_is_not_touched` en `crates/clawg-core/src/memory/upkeep/bootstrap.rs`; el nombre `pre-reembed` en `snapshot_names_sort_in_time_order` (`backup.rs`). La regla de que el contrato se escribe al final está en los tests de `reembed_all` de `maintenance.rs`.

## Descarga del modelo

El daemon consigue el modelo con `ensure_model` (`crates/clawg-core/src/memory/embedding/model_download.rs:472`): en el primer arranque lo baja y en los siguientes lo lee de la caché. Es la única entrada de producción: arma un `ModelSource` (`:446`) con el origen, el oráculo de disco, la espera entre intentos, los plazos y el manifiesto, y llama a `ensure_model_from` (`:499`), la que un test usa con su propio `ModelSource`. La caché se lee y se verifica en un solo lugar, `read_verified` (`:605`).

**Definiciones:**
- **Caché:** los cinco archivos del modelo en `<data>/models/multilingual-e5-small/`, cada uno con el SHA-256 fijado en `ALL_FILES` (`model_download.rs:92`).
- **Intento:** una petición de un archivo, desde el envío hasta el último byte.
- **Corrida:** una llamada a `ensure`: el arranque, cada reintento del bootstrap ([`specs/ingest`](../ingest/spec.md), «Reintento del bootstrap») y cada reparación («Una recarga que falla no deja nada roto»).

### La caché primero, y sólo se baja lo que falta

Si los cinco archivos de la caché pasan su SHA-256, `ensure` MUST devolverlos sin emitir eventos de progreso, sin chequear el disco y sin tocar la red. Si falta alguno o no pasa, MUST pedir 600 MB libres (`MIN_FREE_BYTES`, `model_download.rs:228`) antes del primer byte y MUST bajar sólo esos (`fetch`, `:523`). Cada archivo MUST tener 3 intentos, con esperas de 5 y 30 s entre ellos (`RETRY_BACKOFF_SECS`, `:248`; `download_one`, `:896`). Cada intento MUST empezar de un `.partial` vacío y borrarlo si falla, y ninguno MUST quedar al terminar la corrida, bien o mal. El archivo bajado MUST reemplazar al de la caché sólo después de verificar su hash, renombrando el `.partial` (`commit_file`, `:1132`). Un SHA-256 distinto MUST terminar la corrida sin gastar los intentos que quedan: el origen mandó otros bytes enteros y volvería a mandarlos. Una corrida que baja algo emite `Start`, `Chunk` y `Verify`, nunca `Done`, que es del bootstrap después de cargar; una que falla termina con un solo `Error` (`DownloadProgress`, `:399`).

#### Escenario: la caché completa
- GIVEN los cinco archivos con su SHA-256
- WHEN corre `ensure`
- THEN no hay ninguna petición ni ningún evento, y el disco no se mira

#### Escenario: un archivo alterado en el origen
- GIVEN un origen que manda otros bytes para `onnx/model.onnx`
- WHEN corre `ensure`
- THEN hay una sola petición de ese archivo, la corrida termina con `ChecksumMismatch` y no queda ningún `.partial`

**Tests:** `skips_download_when_all_files_cached`, `cached_path_skips_disk_check`, `downloads_only_missing_files`, `corrupt_cached_file_triggers_redownload`, `insufficient_disk_returns_err_no_http`, `sufficient_disk_passes_preflight`, `retry_succeeds_on_second_attempt`, `three_failures_returns_network_err_and_stops`, `sha_mismatch_after_retries_returns_checksum_err`, `network_failure_returns_err_no_partial_files`, `successful_download_leaves_no_partial_files`, `real_backoff_uses_correct_secs_table`, `lifecycle_events_in_expected_order` y `error_path_emits_exactly_one_terminal_error_event` (`model_download.rs`).

### Plazos de red

La descarga MUST usar un cliente con 30 s para conectar y 60 s por lectura (`DOWNLOAD_TIMEOUTS`, `model_download.rs:466`), armado una vez por corrida (`fetch`, `:558-562`). El plazo de lectura se reinicia con cada lectura y cubre también la espera de las cabeceras. MUST NOT haber un plazo total: un enlace lento que sigue mandando bytes termina. Un plazo vencido MUST terminar el intento como fallido, borrar su `.partial` y pasar al siguiente intento como cualquier otro error de red. Un cliente que no se puede armar MUST ser un error de la corrida (`DownloadError::Client`, `:413`), que el bootstrap reintenta.

#### Escenario: el servidor se calla a mitad
- GIVEN un servidor que responde `200` con cabeceras y unos bytes y después no manda nada sin cerrar
- WHEN `ensure` baja ese archivo
- THEN cada intento termina al vencer el plazo de lectura, y `ensure` vuelve con un error que lo dice y sin `.partial`

#### Escenario: el servidor acepta y no contesta
- GIVEN un servidor que acepta la conexión y nunca manda cabeceras
- WHEN `ensure` baja ese archivo
- THEN cada intento termina al vencer el plazo de lectura y `ensure` vuelve con error

**Tests:** `a_body_that_stops_arriving_fails_the_attempt`, `a_server_that_never_answers_fails_the_attempt` y `the_download_waits_30_s_to_connect_and_60_s_per_read` (`model_download.rs`). Con los plazos reales, un espejo en loopback que acepta y no contesta deja el embedder `failed` a los 3 min 35 s (tres intentos de 60 s y las esperas de 5 y 30 s), medido con el binario en la verificación del archivo.

### RM1. Un hash por archivo, fuera de los hilos del runtime

Leer y hashear la caché MUST correr en una tarea bloqueante (`check_cache_off_runtime`, `model_download.rs:656`), no en un hilo del runtime asíncrono, en el arranque y en cada recarga. El worker de ingest MUST leer, verificar y parsear `tokenizer.json` en una tarea bloqueante (`ingest_worker_future`, `crates/clawg-core/src/runtime.rs:477`). En una corrida, cada archivo MUST hashearse una sola vez: el de la caché al leerlo (`check_cache`, `model_download.rs:734`). Sólo la corrida que baja el ONNX lo hashea una segunda vez, al verificarlo desde la caché tras renombrarlo. El ONNX MUST NOT juntarse en memoria ni armarse desde bytes: la carga recibe la vista de sólo lectura sobre la que se hasheó (`verified_onnx`, `model_download.rs:814`; `OnnxFile`, `model_download.rs:335`). Los archivos chicos (el tokenizer y la configuración) se entregan desde memoria, hasheados una vez. El cierre del archivo bajado (`sync_all` y el `rename`) MUST correr en una tarea bloqueante. Un archivo que anuncia o trae más de 600 MB (`MAX_FILE_BYTES`, `model_download.rs:1093`, lo que pide libre el chequeo de disco y más que cualquier archivo del modelo) MUST fallar sin reintentar; el tope se cuenta con los bytes que llegan, sin juntarlos en memoria (`DownloadError::TooLarge`, `model_download.rs:425`).

#### Escenario: falta un archivo chico
- GIVEN la caché completa salvo `config.json`
- WHEN corre `ensure`
- THEN el ONNX se lee y se hashea una vez y sólo se pide `config.json`

#### Escenario: la caché devuelve el ONNX como una vista
- GIVEN una caché completa con un ONNX mínimo cuyo SHA-256 se inyecta como esperado
- WHEN corre `ensure`
- THEN el ONNX verificado llega a la carga como una vista, sin copiar sus bytes, y la sesión se arma desde esa vista

#### Escenario: un byte cambiado
- GIVEN el mismo `model.onnx` con un byte cambiado
- WHEN corre `ensure`
- THEN el archivo se rechaza y se pide de nuevo

#### Escenario: la carga retiene el archivo (sólo Windows)
- GIVEN una carga que tiene el archivo
- WHEN otro handle intenta abrirlo para escribir, renombrarlo, borrarlo o renombrar otro archivo encima
- THEN cada intento falla con un error de compartir (5 o 32), y una lectura con `FILE_SHARE_READ` abre
- AND cuando la carga vuelve, con la sesión armada o con error, todo eso anda

#### Escenario: la corrida que baja el modelo
- GIVEN una caché sin `model.onnx`
- WHEN corre `ensure` contra un servidor que lo sirve
- THEN el ONNX se escribe a `.partial` con su hash, se renombra y se carga desde la caché, sin guardar el cuerpo, y sólo en esa corrida se hashea dos veces
- AND un archivo chico faltante se entrega desde memoria, sin releerlo

**Tests** (`model_download.rs`, salvo que se diga otro): `the_cache_check_hands_the_onnx_over_as_a_read_only_view`, `a_view_of_a_changed_onnx_is_refused`, `a_downloaded_onnx_is_not_kept_in_memory_and_is_loaded_from_the_cache`, `each_file_is_hashed_once_per_run` (el ONNX bajado se hashea dos veces y cada chico una), `a_body_that_outgrows_the_cap_while_streaming_is_refused`, `a_load_holds_the_model_file_against_writes_until_the_session_returns` y `the_model_file_is_free_again_after_a_failed_load` (`#[cfg(windows)]`, en un directorio con «ñ»), `a_session_is_built_from_the_verified_view` (`embedder.rs`); se conservan `the_cache_check_leaves_the_runtime_thread_free` y `a_file_larger_than_any_model_file_is_refused_without_holding_it`, y `the_worker_resolves_the_tokenizer_off_the_runtime_thread` (`runtime.rs`).

### RM2. La carga y la reparación no se pisan

La reparación corre en el mismo proceso que la carga (`repair_in_background`, `crates/clawg-core/src/memory/upkeep/bootstrap.rs:505`, que corre `ensure` bajo una marca `AtomicBool`), y ningún comando de `clawg-cli` escribe en `<data>/models/`. Un candado del proceso (`CacheLock`, `model_download.rs:315`) MUST cubrir la carga desde que abre el archivo hasta que vuelve `commit_from_memory`, y la reparación MUST tomarlo antes de renombrar `.partial` sobre `model.onnx`, así que espera a que la carga suelte el archivo.

- Si la apertura de la carga falla por compartir (errores 5, 32 o 33 de Windows, por ejemplo un antivirus), MUST reintentarse con esperas crecientes que suman unos 2 s (`OPEN_RETRY_WAITS_MS`, `model_download.rs:746`).
- Si sigue fallando, el pedido MUST contestar que el modelo no está listo, con una línea en el log. MUST NOT lanzar una reparación ni una descarga, MUST NOT contar el archivo como faltante en el arranque (`needs_repair`, `bootstrap.rs:500`, e `is_sharing_conflict`, `model_download.rs:752`) y MUST NOT volver a leer el ONNX a un `Vec`.
- El código y los tests MUST NOT comparar `ErrorKind`: Rust deja el 32 como `Uncategorized`. Se compara el código crudo del sistema.

#### Escenario: una reparación con una carga en curso
- GIVEN una carga que tiene el archivo
- WHEN una reparación quiere renombrar `.partial` sobre `model.onnx`
- THEN espera, y renombra después de que la carga lo soltó

#### Escenario: una apertura que se libera dentro del plazo
- GIVEN un archivo abierto por otro con un plazo de compartir que termina antes de 2 s
- WHEN la carga lo abre
- THEN reintenta y carga

#### Escenario: una apertura que sigue chocando
- GIVEN un archivo que no se libera en el plazo
- WHEN la carga lo abre
- THEN el pedido contesta que el modelo no está listo, queda una línea en el log y no se lanza ninguna reparación ni ninguna descarga

**Tests:** `a_repair_waits_for_a_load_to_release_the_model_file`, `a_sharing_violation_on_open_is_retried_within_the_wait` y `the_wait_for_an_open_is_bounded_and_only_windows_sharing_errors_count` (`model_download.rs`; el primero es `#[cfg(windows)]`), `a_persistent_sharing_violation_answers_not_ready_without_a_repair` y `only_a_busy_file_spares_the_repair` (`bootstrap.rs`), y `a_persistent_sharing_violation_is_not_a_missing_file_at_start` y `a_held_file_wins_over_a_missing_one` (`model_download.rs`, `#[cfg(windows)]`). Que no se vuelve a un `Vec` lo garantiza el tipo: fuera de los tests, `OnnxFile` no tiene una variante en memoria.

### El origen: `CLAWG_HF_BASE_URL`

Sin la variable, vacía o con sólo espacios, el origen MUST ser `https://huggingface.co/intfloat/multilingual-e5-small/resolve/main` (`HF_BASE_URL`, `model_download.rs:27`). Con ella, MUST aceptar una URL `https://` con cualquier host y una `http://` sólo con host `localhost`, `127.0.0.1` o `[::1]` (`base_url_from`, `:209`, pura). Cualquier otro valor MUST ser un error que nombra la variable y lo que se acepta, MUST NOT caer en silencio al origen por defecto y MUST NOT chequear la caché ni el disco ni hacer ninguna petición (`ensure_model`, `:477`), así que falla aunque la caché esté completa. El error MUST NOT repetir el valor, que puede llevar credenciales: dice el esquema y el host. Una `/` final MUST ignorarse. Los SHA-256 fijados MUST verificarse con cualquier origen. La variable se lee en cada corrida, y un valor inválido es un error de descarga que el bootstrap reintenta como cualquier otro ([`specs/ingest`](../ingest/spec.md), «Reintento del bootstrap»).

#### Escenario: un valor que no es https ni loopback
- GIVEN `CLAWG_HF_BASE_URL=http://example.com`
- WHEN arranca el daemon
- THEN `embedder` queda `failed` y `embedder_error` nombra la variable y lo que se acepta, sin ninguna petición

**Tests:** `the_base_url_defaults_to_hugging_face`, `the_base_url_takes_https_and_loopback_http` y `a_base_url_that_is_not_https_or_loopback_is_refused` (`model_download.rs`). Que la corrida falla sin pedir nada no tiene test: lo comprobó el binario en la verificación del archivo.

## Ciclo de vida del embedder

El daemon envuelve el modelo en un `IdleEmbedder` (`crates/clawg-core/src/memory/embedding/idle_embedder.rs:267`), que lo suelta tras un tiempo sin uso y lo vuelve a cargar cuando una llamada necesita un vector, y que recarga también un modelo cuyo hilo de inferencia murió. Lo envuelve siempre, también con `CLAWG_EMBEDDER_IDLE_MINUTES=0`. Lo arma `unloading_when_idle` (`crates/clawg-core/src/memory/upkeep/bootstrap.rs:452`), con la lectura de la caché para recargar, la descarga para repararla y la sonda de memoria del daemon, cableado en `crates/clawg-cli/src/daemon/serve.rs:147`.

**Definiciones:**
- **Tiempo de ocio:** los minutos de `CLAWG_EMBEDDER_IDLE_MINUTES` (`IDLE_MINUTES_VAR`, `idle_embedder.rs:32`), 10 si falta o está vacía.
- **Residente:** el modelo está en memoria y una llamada no necesita cargarlo.
- **Uso:** una llamada de embedding, desde que pide el modelo (incluida su carga) hasta que vuelve.
- **Hilo muerto:** una llamada al modelo devuelve `EmbedError::WorkerGone` (`crates/clawg-core/src/memory/embedding/embedder.rs:217`): el hilo `embedder-worker`, dueño de la sesión, terminó o soltó la petición sin contestarla.
- **Línea de base:** la memoria privada del mismo build con el embedder falso (`CLAWG_TEST_EMBEDDER=fake`) y sólo `tokenizer.json` en su directorio de datos.

### Soltar el modelo ocioso

El daemon MUST soltar el modelo cuando pasó el tiempo de ocio desde el último uso y no hay ningún uso en curso (`should_unload`, `idle_embedder.rs:62`, pura). Un uso MUST reiniciar la cuenta. Con `CLAWG_EMBEDDER_IDLE_MINUTES=0` MUST NOT soltarlo nunca: el `IdleEmbedder` se arma sin barrido. Un valor que no es un número entero de minutos SHOULD avisar en el log y MUST usar 10, sin impedir el arranque. El barrido corre cada cuarto del tiempo de ocio, entre 1 y 60 s (`sweep_period`, `idle_embedder.rs:68`), y termina con el embedder.

#### Escenario: se suelta tras el ocio
- GIVEN un modelo residente con un tiempo de ocio de 10 minutos
- WHEN pasan 10 minutos sin usos
- THEN deja de ser residente

#### Escenario: un uso largo lo retiene
- GIVEN una llamada de embedding que dura más que el tiempo de ocio
- WHEN se cumple el tiempo de ocio durante la llamada
- THEN el modelo sigue residente, y la cuenta empieza cuando la llamada vuelve

**Tests:** `a_model_goes_only_after_the_idle_time_with_nothing_in_flight`, `an_unused_model_is_unloaded_after_the_idle_time`, `each_use_restarts_the_idle_time`, `a_call_in_flight_keeps_the_model_past_the_idle_time`, `the_idle_time_defaults_to_ten_minutes_and_zero_keeps_the_model`, `an_idle_time_that_is_not_whole_minutes_is_refused`, `with_no_idle_time_the_model_stays_and_a_dead_worker_is_still_recovered` y `the_sweeper_ends_with_the_embedder` (`idle_embedder.rs`).

### Recargar a demanda, una sola vez

Una llamada con el modelo suelto MUST cargarlo con la misma carga del arranque sobre los archivos de la caché, leídos y verificados otra vez (`cached` y `load`, en `unloading_when_idle`; `load_cached_model`, `crates/clawg-core/src/memory/embedding/model_download.rs:631`), y MUST devolver el mismo vector que antes de soltarlo. Una recarga MUST NOT tocar la red. Una recarga MUST NOT volver a parsear el tokenizer («Un solo tokenizer por proceso»). Las llamadas que llegan durante una carga MUST compartirla. `model_id`, `dimensions` y los prefijos MUST NOT cargar el modelo.

#### Escenario: varias llamadas, una carga
- GIVEN el modelo suelto
- WHEN llegan 8 llamadas a la vez
- THEN el modelo se carga una vez y las 8 responden

**Tests:** `a_call_after_an_unload_loads_the_model_again_and_gets_the_same_vector`, `calls_arriving_while_the_model_is_away_share_one_load` e `identity_and_prefixes_never_load_the_model` (`idle_embedder.rs`); `a_reload_does_not_parse_the_tokenizer_again` y `an_idle_unloading_embedder_reloads_through_the_same_files_and_load` (`bootstrap.rs`, con una descarga que hace fallar el test si se llama); `the_cached_model_never_touches_the_network` (`model_download.rs`).

### Una recarga que falla no deja nada roto

Una recarga cuya caché no pasa (falta un archivo, no se lee o tiene otro SHA-256; `DownloadError::NotCached`, `crates/clawg-core/src/memory/embedding/model_download.rs:417`) MUST responder «no listo» (`EmbedError::NotReady`) sin esperar ninguna descarga, y MUST lanzar una reparación: `ensure` en una tarea del runtime, fuera del cerrojo del modelo, salvo que ya haya una en curso, así que hay a lo sumo una a la vez (`repair_in_background`, `bootstrap.rs:505`). La reparación no carga el modelo: la llamada siguiente que encuentre la caché reparada MUST cargarla. Una reparación que falla MUST dejarlo en el log, y la llamada siguiente MAY lanzar otra. Cualquier otra recarga que falla MUST responder «no listo» igual, y la llamada siguiente MUST intentar otra vez. Una recarga que trae otro `model_id` u otra dimensión MUST rechazarse igual: los vectores nuevos no pueden caer en otro espacio que los guardados. El estado del embedder MUST NOT pasar a `failed` por una recarga ni por una reparación.

El cerrojo del modelo queda tomado lo que tarda leer y hashear la caché, nunca lo que tarda la red. La lectura de una recarga MUST empezar por los archivos chicos (los tres de configuración, después `tokenizer.json` y al final el ONNX, `FileKind::read_cost`) y MUST cortar en el primero que no pasa (`Reading::UntilOneFails`, `model_download.rs:674`, en `load_cached_from`, `:635`), así que un archivo chico dañado da el «no listo» sin hashear el ONNX, y `NotCached` nombra sólo ese archivo; la reparación vuelve a leer todo. El arranque MUST leer los cinco (`Reading::Whole`), porque baja cada uno que no pasa. Cuando la recarga leía los cinco, medido el 2026-10-19 con el modelo real en un build debug en Windows, las dos búsquedas del escenario respondían en 8,7 y 9,2 s, lo que una recarga buena tarda en leer y verificar la caché (9,5 s).

#### Escenario: un archivo borrado del modelo suelto
- GIVEN el modelo suelto, `tokenizer_config.json` borrado de la caché y una descarga que tarda
- WHEN llegan dos búsquedas seguidas
- THEN las dos responden `503 embedder_not_ready` (`embed_failure`, `crates/clawg-cli/src/daemon/api.rs`) sin esperar la descarga, y hay una sola en curso
- AND cuando la descarga termina, la búsqueda siguiente carga el modelo y responde

#### Escenario: la recarga corta en el primer archivo que falla
- GIVEN una caché sin `tokenizer_config.json` y con el ONNX y `tokenizer.json` alterados
- WHEN se lee para una recarga
- THEN `NotCached` nombra sólo `tokenizer_config.json`
- AND el arranque sobre la misma caché baja los tres y carga el modelo

**Tests:** `a_failed_load_is_not_ready_and_the_next_call_tries_again` y `a_model_that_comes_back_as_another_model_is_refused` (`idle_embedder.rs`); `a_reload_with_a_damaged_cache_is_not_ready_and_repairs_it_once_in_the_background` (`bootstrap.rs`); `a_reload_stops_at_the_first_file_that_fails_reading_the_small_ones_first` y `the_cached_model_never_touches_the_network` (`model_download.rs`); `a_search_whose_model_cannot_load_again_answers_not_ready` (`crates/clawg-cli/tests/api.rs`).

### Un pánico en la inferencia contesta y suelta la sesión

Cuando la inferencia de una petición entra en pánico, el hilo de inferencia (`serve_requests`, `crates/clawg-core/src/memory/embedding/embedder.rs:621`, con `catch_unwind`) MUST contestar esa petición con `EmbedError::InferenceFailed`, cuyo texto MUST decir `inference panicked` y la causa del pánico, MUST dejarlo en el log y MUST terminar, soltando la sesión. MUST NOT inferir otra petición con esa sesión. Las peticiones que esperaban en la cola MUST recibir `WorkerGone`. El hilo MUST NOT inferir una petición cuyo llamante ya soltó la respuesta cuando la toma; puede inferir una que se suelta durante la inferencia, a lo sumo un lote por llamante.

No se conoce un camino que haga entrar en pánico a la inferencia (ver [embedder-recovery](../../changes/archive/2026-10-19-embedder-recovery/exploration.md)): este requisito y el siguiente cubren un fallo posible, no uno observado. La llamada que entró en pánico ve el error: un `500` en búsqueda y `recall_context`, y en el ingest un save `failed` con `embed failed: inference panicked: …`.

#### Escenario: la primera petición entra en pánico
- GIVEN un hilo cuya inferencia entra en pánico
- WHEN llega una petición
- THEN su llamante recibe `InferenceFailed` con `inference panicked`
- AND la petición siguiente recibe `WorkerGone`, y el hilo terminó

#### Escenario: un llamante que se fue
- GIVEN una petición en cola cuyo llamante se fue y otra cuyo llamante espera
- WHEN el hilo las toma
- THEN la inferencia corre una vez, para la segunda

**Tests:** `a_panicking_inference_answers_its_caller_and_ends_the_worker` y `a_request_whose_caller_is_gone_is_not_inferred` (`embedder.rs`).

### Un hilo muerto se recupera en la misma llamada

Cuando el modelo devuelve `WorkerGone`, `IdleEmbedder` (`with_model` y `discard`, `idle_embedder.rs:218` y `:205`) MUST descartarlo, salvo que la celda ya tenga otro modelo (una recuperación concurrente, comparada por `Arc::ptr_eq`), MUST marcarlo no residente y MUST repetir la llamada una vez sobre un modelo cargado con la misma recarga del modelo suelto. Las llamadas que encuentran el mismo hilo muerto a la vez MUST compartir una sola recarga. Si la repetición también encuentra el hilo muerto, la llamada MUST responder `NotReady`. `WorkerGone` MUST NOT salir de `IdleEmbedder`, así que búsqueda y `recall_context` responden el `503 embedder_not_ready` de una recarga que falla, y el ingest deja el save pendiente. Con `CLAWG_EMBEDDER_IDLE_MINUTES=0` vale igual. `embedder` en `/health` MUST seguir en `ready`; `embedder_resident` es `false` mientras el modelo está descartado.

Una recarga que reemplaza un modelo muerto MUST NOT ocurrir menos de `RECOVERY_INTERVAL` (60 s, `idle_embedder.rs:42`) después de la anterior: entretanto el modelo queda descartado y toda llamada MUST responder `NotReady`; la primera llamada pasado el minuto MUST recargar. La primera recuperación MUST NOT esperar. La recarga del modelo soltado por ocio no cuenta y no espera, y una recarga de recuperación que falla no retiene las siguientes: un modelo que muere en cada llamada se lee, se verifica y se arma a lo sumo una vez por minuto, en vez de en cada llamada.

#### Escenario: el hilo murió entre dos llamadas
- GIVEN un modelo residente cuyo hilo terminó
- WHEN llega una búsqueda
- THEN el modelo se recarga una vez y la búsqueda responde

#### Escenario: dos llamadas a la vez
- GIVEN dos llamadas en curso sobre el mismo modelo cuyo hilo muere
- WHEN las dos reciben `WorkerGone`
- THEN el modelo se recarga una vez y las dos responden con el modelo nuevo

#### Escenario: un modelo que muere en cada recarga
- GIVEN un modelo cuyo hilo muere en cada llamada, también después de recargarlo
- WHEN llegan llamadas seguidas durante un minuto
- THEN el modelo se recarga una vez en ese minuto, y las llamadas responden `NotReady`
- AND la primera llamada pasado el minuto lo recarga otra vez

#### Escenario: ocio `0`
- GIVEN un `IdleEmbedder` sin tiempo de ocio
- WHEN pasan horas sin llamadas
- THEN el modelo sigue residente
- AND si su hilo muere, la llamada siguiente lo recarga y responde

**Tests:** `a_model_whose_worker_is_gone_is_loaded_again_within_the_call`, `calls_that_find_the_worker_gone_together_share_one_reload`, `a_model_that_keeps_dying_is_reloaded_at_most_once_a_minute` y `with_no_idle_time_the_model_stays_and_a_dead_worker_is_still_recovered` (`idle_embedder.rs`); `without_an_idle_time_the_loaded_model_is_still_wrapped` (`bootstrap.rs`).

### Las herramientas funcionan con el modelo suelto

Buscar, guardar, restaurar y `recall_context` con el modelo suelto MUST esperar la recarga y responder como con el modelo residente. `embedder` en `/health` MUST seguir en `ready`; si el modelo está en memoria lo dice `embedder_resident` ([`specs/mcp`](../mcp/spec.md), «El modelo en memoria en `/health`»).

**Tests:** `a_search_with_the_model_unloaded_loads_it_and_answers` y `a_save_with_the_model_unloaded_is_stored` (`crates/clawg-cli/tests/api.rs`).

### Registrar un proyecto despierta el modelo

`POST /v1/projects` MUST empezar a cargar un modelo suelto y MUST responder sin esperar esa carga (`embedder.wake()`, `api/projects.rs`; `wake`, `idle_embedder.rs:357`). Con el modelo residente MUST NOT cargar nada. Un modelo despertado MUST contar como recién usado.

#### Escenario: el puente empieza una sesión
- GIVEN el modelo suelto
- WHEN el puente registra su raíz
- THEN la respuesta llega enseguida y el modelo queda residente poco después, sin que nadie haya buscado

**Tests:** `wake_loads_the_model_without_a_caller_waiting` y `a_woken_model_gets_a_full_idle_time` (`idle_embedder.rs`); `registering_a_project_wakes_an_unloaded_model_without_waiting_for_it` (`crates/clawg-cli/tests/api.rs`).

### RM3. Cada carga dice quién la pidió y cuánto costó

Cuando `IdleEmbedder` vuelve a cargar el modelo MUST dejar en el log una línea de `info` con la duración, quién la pidió y, si el daemon le dio una sonda de memoria, la memoria privada antes y después (`load_line`, `crates/clawg-core/src/memory/embedding/idle_embedder.rs:87`):

```
embedding model loaded again in 9234 ms for a wake; private memory 284.0 MiB before, 740.0 MiB after
```

Quién la pidió MUST ser `for a wake` (un registro, [arriba](#registrar-un-proyecto-despierta-el-modelo)), `for a call that embeds` o `for a call that found its worker gone` (una recuperación). Cuando la cargó un `wake`, la primera llamada que use el modelo MUST dejar `the model a wake loaded was first used N s later` (`:153`). Si el modelo se suelta por ocio sin que ninguna llamada lo haya usado, la línea de la descarga MUST terminar con `; no call used it after the wake that loaded it` (`unload_if_idle`, `:231`). Un modelo que cargó una llamada nunca cuenta como despertado.

La sonda es un `MemoryProbe` (`fn() -> Option<u64>`, `crates/clawg-core/src/metrics/mod.rs:15`), porque las llamadas al sistema viven en `clawg-cli` y `clawg-core` no depende del sistema. `clawg serve` pasa `process::private_bytes` y `process::private_peak_bytes` juntas, en un `MemoryProbes` (`crates/clawg-cli/src/daemon/serve.rs:153`; `MemoryProbes`, `crates/clawg-core/src/metrics/mod.rs:20`). Sin sonda (en las pruebas y en `clawg-eval`), la línea no lleva memoria. Nada de esto cambia cuándo se carga o se suelta el modelo.

Con la sonda del pico, la línea MUST decir además el pico de memoria privada del proceso durante esa carga: `IdleEmbedder` lo lee antes y después de cargar. Si subió, MUST nombrar el valor nuevo; si no, MUST decir que sigue en el valor de antes de esta carga. Es el pico del proceso en la ventana de la carga, así que otra tarea que corra a la vez puede ser la que lo subió. En Windows la sonda lee `PeakPagefileUsage` (`crates/clawg-cli/src/daemon/process.rs:122`) y en macOS `ri_lifetime_max_phys_footprint` (`:144`). En Linux no hay pico de `RssAnon`, y sin sonda del pico la línea MUST NOT decir nada del pico. El pico MUST NOT escribirse en `metrics.db`.

Con pico, la línea termina así:

```
embedding model loaded again in 9234 ms for a wake; private memory 284.0 MiB before, 740.0 MiB after; private peak rose to 1638.4 MiB
embedding model loaded again in 1102 ms for a call that embeds; private memory 301.2 MiB before, 760.5 MiB after; private peak stayed at 1622.0 MiB, set before this load
```

#### Escenario: la carga sube el pico
- GIVEN una sonda del pico que devuelve 1.000 MiB antes y 1.600 MiB después
- WHEN se recarga el modelo
- THEN la línea termina en `private peak rose to 1600.0 MiB`

#### Escenario: la carga no pasa el pico
- GIVEN una sonda del pico que devuelve el mismo valor antes y después
- WHEN se recarga el modelo
- THEN la línea termina en `private peak stayed at …, set before this load`

#### Escenario: sin sonda del pico
- GIVEN un `IdleEmbedder` sin sonda del pico
- WHEN se recarga el modelo
- THEN la línea es la de hoy, sin nada del pico

#### Escenario: un `wake` que nadie usó
- GIVEN un modelo suelto
- WHEN un `wake` lo carga y pasa el tiempo de ocio sin llamadas
- THEN la descarga queda marcada como sin uso después del `wake`
- AND si un `wake` lo carga y después una llamada embebe, la descarga no queda marcada

#### Escenario: una carga que pidió una llamada
- GIVEN un modelo suelto
- WHEN una llamada que embebe lo carga y después pasa el tiempo de ocio
- THEN la descarga no queda marcada

**Tests:** `the_sweep_tells_a_woken_model_nobody_used_from_one_a_call_used`, `a_model_a_call_loaded_is_never_counted_as_woken` y `a_load_names_who_asked_and_the_memory_around_it` (`idle_embedder.rs`); `memory_reads_in_mib` (`crates/clawg-core/src/metrics/mod.rs`); `a_load_line_names_the_peak_when_the_load_raised_it`, `a_load_line_says_when_the_load_did_not_pass_the_peak` y `a_load_line_without_a_peak_probe_is_unchanged` (`idle_embedder.rs`); `the_peak_is_not_written_to_the_metrics_file` (`crates/clawg-cli/src/daemon/metrics.rs`). Las pruebas del ciclo de vida de arriba pasan sin cambiar ninguna aserción.

### La memoria vuelve al sistema

Con el modelo suelto, la memoria privada del daemon MUST quedar cerca de la línea de base. En 10 recargas seguidas, la mediana MUST NOT superar la línea de base en más de 64 MB, y la mediana de las recargas 6 a 10 MUST NOT superar la de las recargas 1 a 5 en más de 16 MB. Vale en Windows y en Linux.

En Linux con glibc, dos cosas lo hacen posible:
- El hilo dueño de la sesión MUST devolver al sistema las páginas libres al soltarla (`return_freed_memory`, `embedder.rs:658`, un `malloc_trim(0)` después de `drop(inference.session)`).
- `clawg serve` MUST dejar todos sus hilos en una sola arena de `malloc` (`keep_one_malloc_arena`, `embedder.rs:681`, `mallopt(M_ARENA_MAX, 1)`), fijada en `main` antes de construir el runtime de tokio (`crates/clawg-cli/src/main.rs:42-46`), porque glibc le asigna la arena a un hilo en su primera asignación. Los demás comandos no la fijan (`Command::loads_the_model`, `crates/clawg-cli/src/cli.rs:176`, pura). Cada carga arma, usa y suelta la sesión en hilos nuevos para ella; con las arenas por hilo de glibc, cada recarga podía estrenar otra arena, y cada una retenía de 6 a 24 MB después del trim.

#### Escenario: diez recargas
- GIVEN `CLAWG_EMBEDDER_IDLE_MINUTES=1` y la línea de base medida en el mismo build
- WHEN diez veces una búsqueda semántica (`POST /v1/search`) carga el modelo y el tiempo de ocio lo suelta
- THEN la mediana de las diez muestras con el modelo suelto no supera la línea de base en más de 64 MB, y la mediana de las recargas 6 a 10 no supera la de las recargas 1 a 5 en más de 16 MB

#### Escenario: un parse en toda la corrida
- GIVEN la misma corrida de diez recargas
- WHEN termina
- THEN el log tiene una sola línea `tokenizer.json parsed`

**Medición, no test:** ningún test de la suite comprueba el trim ni la arena; la prueba es el procedimiento de [embedder-idle-unload, D5, «R7 sobre lo medido»](../../changes/archive/2026-10-17-embedder-idle-unload/design.md#r7-sobre-lo-medido), con el build de la suite y un `CLAWG_TEST_HOME` temporal, muestreando `PrivateMemorySize64` en Windows y `RssAnon` en Linux. La búsqueda es `POST /v1/search`, nunca `clawg memories search`, que es una búsqueda por texto y no carga el modelo. Medido el 2026-10-17: en Windows, 21,3 MB sobre la base y +2,4 entre mitades; en Linux, con la arena única, 7,6 MB sobre la base y +0,0 entre mitades (sin ella, entre 60 y 76 MB y +18). `only_serve_loads_the_model` (`cli.rs`) fija qué comando pide la arena.

### Un solo tokenizer por proceso

El daemon MUST parsear `tokenizer.json` a lo sumo una vez por proceso, y sólo de bytes cuyo SHA-256 verificó. El chunker, el índice de docs y el embedder MUST compartir esa copia, la celda `MemoryRuntime::tokenizer` (`crates/clawg-core/src/runtime.rs:143`). La llenan `resolve_tokenizer_and_chunker` (`crates/clawg-core/src/memory/ingest/worker.rs:1011`), con `load_verified_tokenizer` (`crates/clawg-core/src/memory/embedding/model_download.rs:155`), y `model_loader` (`bootstrap.rs:237`); cada parse deja la línea `tokenizer.json parsed` (`model_download.rs:165` y `:196`). Una recarga MUST NOT volver a parsearlo. El embedder MUST NOT cambiar la configuración del tokenizer compartido. El chunker del worker MUST leer la celda en cada save (`ChatChunker::from_cell`, `crates/clawg-core/src/memory/embedding/chunker/chat.rs:64`): una celda que se llena después de construirlo cambia su troceo sin reiniciar, y un mismo save se corta entero con un solo splitter.

#### Escenario: arranque con el modelo en disco, en cualquier orden
- GIVEN el modelo en disco
- WHEN el worker y la carga del modelo piden el tokenizer, en cualquier orden
- THEN se parsea una vez y los dos reciben el mismo `Arc`

#### Escenario: primer arranque
- GIVEN un directorio sin modelo
- WHEN la carga del modelo baja y verifica los archivos
- THEN la carga parsea el tokenizer y llena la celda, y el chunker del worker, construido antes, parte por tokens desde el save siguiente

#### Escenario: `tokenizer.json` alterado
- GIVEN un `tokenizer.json` con otro SHA-256
- WHEN el worker intenta cargarlo
- THEN no lo parsea

#### Escenario: recarga
- GIVEN el tokenizer ya parseado y el modelo suelto
- WHEN una llamada recarga el modelo
- THEN no hay ningún parse

**Tests:** `the_worker_and_the_model_load_share_one_parse` y `a_reload_does_not_parse_the_tokenizer_again` (`bootstrap.rs`); `a_tokenizer_file_with_another_sha256_is_not_parsed` y `the_chunker_splits_by_tokens_once_the_tokenizer_loads_after_it` (`worker.rs`).

### Los mismos vectores que fastembed

Para el mismo texto y el mismo rol, el embedder MUST devolver los mismos bits que devolvió fastembed 5.13.4 en una CPU y un sistema operativo como los que generaron la referencia. ONNX Runtime elige sus kernels según la CPU y viene compilado aparte para cada sistema, así que en otra CPU o en otro sistema la diferencia máxima por componente MUST NOT pasar de 1e-6. Eso exige una ventana de `EMBED_MAX_TOKENS` (`embedder.rs:179`) que cuenta `<s>` y `</s>` (`window_encodings`, `embedder.rs:242`), relleno hasta el texto más largo del pedido con `pad_token_id` (`pad_right`, `embedder.rs:261`), `token_type_ids` cuando el modelo los pide, pooling por media sobre la máscara y L2. La carga (`from_parts`, `embedder.rs:585`) MUST rechazar (`LoadFailed`) un tokenizer con truncación o relleno propios, un token de `special_tokens_map.json` que el tokenizer no trata como especial, un `model_max_length` menor que `EMBED_MAX_TOKENS` (`check_tokenizer`, `embedder.rs:361`) y un modelo sin salida elegible (`pick_output`, `embedder.rs:286`). La sesión usa el proveedor de CPU sin arena y optimización de grafo nivel 3 (`session_builder`, `embedder.rs:596`).

La sesión de ONNX Runtime MUST usar tantos hilos intra-op como informa `std::thread::available_parallelism()` (`session_threads`, `embedder.rs:583`). Si esa llamada falla, la sesión MUST armarse con `FALLBACK_SESSION_THREADS` = 2 (`embedder.rs:575`) y el daemon SHOULD registrar un `warn` con la causa. Una falla de esa llamada MUST NOT impedir la carga del modelo. La decisión es pura (`threads_from`, `embedder.rs:578`): no lee el sistema. Los binarios de evaluación (`EvalMemo::open` y el bloque `index` de `rag-eval --docs`) MUST usar el mismo número, y MUST NOT fallar ni dejar de usar la memoria de vectores porque falte el dato.

#### Escenario: un texto largo conserva `</s>`
- GIVEN un texto de más de `EMBED_MAX_TOKENS` tokens
- WHEN se codifica
- THEN se corta a la ventana y `</s>` queda al final, dentro de los 512 tokens

#### Escenario: un lote de largos mezclados
- GIVEN un pedido con textos de largos distintos
- WHEN se codifica
- THEN cada texto se rellena hasta el más largo del pedido con `pad_token_id`, y ids, máscara y tipos son los de fastembed

#### Escenario: tokens especiales literales en el texto
- GIVEN un texto con `<s> </s> <pad> <unk> <mask>` escritos
- WHEN se codifica y se hace el pooling
- THEN el vector es el que dio fastembed

#### Escenario: otro sistema con la misma CPU
- GIVEN la fixture generada en Windows y una máquina Linux con la misma arquitectura, AVX2, AVX-512F y FMA
- WHEN se comparan los vectores
- THEN se comparan con tolerancia 1e-6, no por bits

#### Escenario: los mismos textos en el orden del refresco
- GIVEN la fixture, con el caso «a batch of 17» y el caso «a batch of 17, longest first», que embebe esos 17 textos en una sola llamada y en el orden que el refresco de docs les da (`eval_api::passage_order`, que delega en el de producción, así que la fixture fija el orden de producción y no una copia)
- WHEN se compara, por cada texto, su vector en un caso y en el otro
- THEN la diferencia mayor es a lo sumo 1e-6 en cualquier CPU, y un test que no necesita el modelo informa cuántos textos dan los mismos bits; la tolerancia de la fixture no se agranda para absorber el orden

#### Escenario: la máquina informa sus hilos
- GIVEN `available_parallelism()` devuelve 12
- WHEN se decide el número de hilos
- THEN es 12

#### Escenario: la máquina no los informa
- GIVEN `available_parallelism()` devuelve un error
- WHEN se decide el número de hilos
- THEN es 2, y la carga sigue

**Tests:** `an_encoding_matches_the_tokenizer_configured_like_fastembed`, `a_long_text_is_cut_to_the_window_and_keeps_its_closing_token`, `mean_pooling_matches_fastembeds_formula_bit_for_bit`, `the_load_refuses_a_tokenizer_with_its_own_truncation_or_padding`, `the_load_refuses_a_special_token_the_tokenizer_does_not_treat_as_special`, `the_load_refuses_a_model_window_shorter_than_embed_max_tokens`, `the_output_is_picked_like_fastembed`, `the_cpu_provider_turns_its_arena_off`, `the_session_takes_every_thread_the_machine_reports` y `an_unknown_parallelism_falls_back_to_two_threads` (`embedder.rs`); `session_threads_is_the_count_the_session_builds_with` (`crates/clawg-core/src/eval_api.rs`); `the_vectors_are_the_ones_fastembed_gave` y `the_comparison_is_by_bits_only_on_the_cpu_that_made_the_fixture` (`crates/clawg-core/tests/e5_golden.rs`; el primero, ignorado por defecto, necesita los archivos del modelo por `CLAWG_E5_MODEL_DIR` y se corre con `--ignored`, y con el caso del orden del refresco); `a_batch_longest_first_stays_within_the_tolerance_of_the_batch_in_order` (mismo archivo; lee sólo la fixture, así que corre con la suite, y en la CPU que la generó informa 17 de 17 vectores con los mismos bits en los dos órdenes). Verificado el 2026-10-17: bits exactos en la CPU de Windows que generó la fixture, y en Linux (Xeon con AVX2, AVX-512F y FMA) una diferencia máxima de 8,9e-8 en los 32 vectores.

## Snapshots

### Un snapshot es completo y no se ve a medias

Un snapshot MUST contener todo lo commiteado, incluido lo que está sólo en el WAL, con las tablas vec0 y FTS consultables. MUST escribirse a un `.tmp` en el directorio de backups y renombrarse al terminar, y en Unix el directorio MUST sincronizarse después del `rename`, o un corte de luz podría dejar sin snapshot una migración ya aplicada (`sync_dir`, `backup.rs:433`); uno fallido MUST NOT dejar archivos (`snapshot_into`, `backup.rs:305`).

El nombre MUST ser `memory-<AAAA-MM-DD>T<hh-mm-ss.mmm>Z-<motivo>.db` en UTC, de una función pura (`snapshot_name`, `backup.rs:190`), de modo que el orden alfabético sea el cronológico. Por ejemplo, 1791827476123 ms y `manual` dan `memory-2026-10-12T17-51-16.123Z-manual.db`.

Un snapshot MUST incluir el outbox, y con él el texto enmascarado de los saves que esperaban o habían fallado. Un `restore` MUST reemplazar las filas pendientes por las del snapshot: las de la base reemplazada quedan sólo en el `pre-restore` que `restore` ya escribe, y no se traspasan, porque mezclar filas de dos bases rompería el orden y los ids del progreso. `clawg purge` nombra los snapshots con una fila del outbox que contiene el texto purgado ([`specs/secrets`](../secrets/spec.md), R6).

**Tests:** `a_snapshot_includes_writes_still_in_the_wal`, `a_snapshot_keeps_vectors_and_full_text_searchable`, `snapshot_names_sort_in_time_order`, `snapshot_names_parse_back_to_their_reason` y `a_failed_snapshot_leaves_no_file_behind` (`backup.rs`); `a_directory_syncs_and_a_missing_one_says_so` (`backup.rs`, sólo en Unix); `a_snapshot_does_not_wait_behind_the_stores_connection` y `a_snapshot_holds_the_rows_still_in_the_wal` (`runtime.rs`), que cubren la conexión propia. Que el snapshot lleve el outbox y que un `restore` lo reemplace no tienen test propio: es lo que hace copiar la base entera.

### Retención

Después de cada snapshot automático, el directorio de backups MUST conservar los 5 automáticos más nuevos (`AUTO_KEEP`, `backup.rs:290`) y, además, el más nuevo de cada motivo automático (`pre-migration`, `pre-restore`, `pre-reembed`, `pre-import`, `pre-move`, `pre-rekey`, `pre-undo`, `pre-merge`, `pre-delete`), de modo que una racha de restores o re-embeds no saque el `pre-migration` que es la vuelta atrás de una actualización; los demás automáticos se borran. Los `manual` MUST NOT borrarse nunca, y un archivo con otro nombre MUST NOT tocarse. La elección es pura (`to_prune`, `backup.rs:297`); el borrado es best-effort.

#### Escenario
- GIVEN 7 snapshots automáticos, 2 manuales y un `notas.txt`
- WHEN se hace un snapshot automático más
- THEN quedan los 5 automáticos más nuevos, los 2 manuales y `notas.txt`

#### Escenario: una racha de otro motivo no saca al único `pre-migration`
- GIVEN un `pre-migration`, un `pre-reembed` y 7 `pre-restore` más nuevos
- WHEN se calcula qué podar
- THEN sólo se podan los 2 `pre-restore` más viejos; el `pre-migration` y el `pre-reembed` quedan

**Tests:** `pruning_keeps_the_newest_automatic_snapshots_and_every_manual_one`, `pruning_keeps_the_newest_snapshot_of_every_automatic_reason` y `an_automatic_snapshot_prunes_older_automatic_ones` (`backup.rs`).

## Backup y restore

### `clawg backup`

`clawg backup [--profile P]` (`crates/clawg-cli/src/main.rs:140`) MUST producir un snapshot `manual` e imprimir su ruta.

- Con el daemon andando, MUST pedirlo por `POST /v1/backup` (con el token; `crates/clawg-cli/src/daemon/api/portability.rs`, la ruta en `router`), que lo hace en una conexión propia y corta, dentro de `spawn_blocking`, para que el `VACUUM INTO` no deje esperando detrás a cada llamada de la conexión del daemon (`MemoryStore::snapshot`, `crates/clawg-core/src/memory/store/db.rs:280`), y responde `{"path": "..."}`. El store en memoria de las pruebas, sin archivo, copia por su propia conexión.
- Sin daemon, MUST tomar el lock del store con el titular `Maintenance` (`crates/clawg-core/src/memory/store/store_lock.rs:59`), copiar sin migrar y soltar el lock (`backup_offline`, `backup.rs:339`).
- Sin `memory.db`, MUST decir que no hay base, sin crear el directorio de datos.

**Tests:** `backup_endpoint_writes_a_manual_snapshot` (`crates/clawg-cli/tests/api.rs`), `backup_takes_only_a_profile` (`cli.rs`), `an_offline_backup_copies_without_migrating`, `an_offline_backup_refuses_a_held_store` y `an_offline_backup_of_nothing_says_so` (`backup.rs`).

### `clawg restore`

`clawg restore <ARCHIVO> [--profile P]` (`main.rs:157`, `restore`, `backup.rs:362`) MUST, en este orden:

1. crear el directorio de datos si no existe, y tomar el lock; si lo tiene el daemon, MUST fallar diciendo que se pare con `clawg stop` (`crates/clawg-cli/src/restore.rs:23`);
2. rechazar un archivo con un `-wal` no vacío al lado: abierto, el archivo se lee con lo de su WAL, pero sólo se copia el archivo, así que esos commits pasarían la validación y se perderían. Después, validar el archivo en sólo lectura: `PRAGMA quick_check` = `ok`, con historial de refinery, y un plan que no sea `Newer`, `Diverged` ni `Fresh` (`check_restorable`, `backup.rs:444`). Si no pasa, MUST fallar sin tocar nada;
3. copiar el archivo a `memory.db.restore-tmp` con `fsync` por un handle abierto para escritura, porque en Windows uno de sólo lectura falla con "Access is denied" (`stage`, `backup.rs:383`), antes del paso 4, cuya poda puede borrar el archivo que se restaura;
4. si existe `memory.db`, hacer un snapshot `pre-restore` y un `wal_checkpoint(TRUNCATE)` (`keep_and_replace`, `backup.rs:390`). Si falla, MUST fallar sin reemplazar nada y sin dejar el temporal;
5. borrar `memory.db-wal` y `memory.db-shm` **antes** del `rename` del temporal sobre `memory.db` (`swap_in`, `backup.rs:411`): al revés, un corte dejaría el WAL viejo junto a la base nueva;
6. imprimir el archivo restaurado y la ruta del `pre-restore`.

Una base restaurada con plan `Pending` MUST abrir en el próximo arranque, que la migra con su propio snapshot.

#### Escenario: restore
- GIVEN una base con las filas A y B, y un snapshot que sólo tiene A
- WHEN se restaura el snapshot
- THEN la base tiene sólo A, `backups/` tiene un `pre-restore` con A y B, y no quedan temporales

#### Escenario: archivo inválido
- GIVEN un archivo de texto, una base SQLite sin historial, una base más nueva que el binario y una ruta que no existe
- THEN cada uno falla nombrando el archivo, y `memory.db` es byte a byte igual

#### Escenario: copia con commits en su WAL
- GIVEN la copia de una base que algo tenía abierta, con su `-wal` al lado
- WHEN se restaura
- THEN falla nombrando el `-wal`, y `memory.db` y `backups/` quedan como estaban

**Tests:** `restore_replaces_the_store_and_keeps_the_previous_one`, `restore_refuses_files_it_cannot_open_safely`, `restore_refuses_a_copy_with_commits_in_its_wal`, `restore_refuses_while_the_daemon_holds_the_store`, `a_restored_older_snapshot_migrates_on_the_next_open`, `restoring_the_oldest_kept_automatic_snapshot_survives_the_pruning` y `restore_onto_a_machine_without_a_data_directory` (`backup.rs`); `a_store_held_by_the_daemon_says_to_stop_it` y `restore_takes_a_file_and_a_profile` (`clawg-cli`).

## Compactación

sqlite-vec 0.1.9 inserta sólo en el bloque más nuevo de una partición (`vec0Update_InsertNextAvailableStep`) y libera un bloque sólo cuando queda vacío (`vec0Update_Delete_DeleteChunkIfEmpty`). El lugar que un borrado deja en un bloque anterior no se vuelve a usar, y el índice de docs borra y reinserta los pasajes de cada archivo que cambia (`replace_doc`, `crates/clawg-core/src/memory/project_docs/mod.rs`). La compactación (`crates/clawg-core/src/memory/upkeep/compaction.rs`) lee los bloques de `<tabla>_chunks` y los vivos de `<tabla>_rowids` en `memory_vectors` y `project_doc_vectors`.

### SC1. Qué bloques se mueven

El tamaño de un bloque es el de su tabla, el que lee `size` en `<tabla>_chunks`: 1.024 en `memory_vectors` y 128 en `project_doc_vectors` ([`specs/project-docs`](../project-docs/spec.md)). En cada partición, los bloques con lugares vacíos MUST moverse, salvo el más nuevo, del más viejo al más nuevo, sólo cuando los lugares vacíos fuera del más nuevo suman un bloque o más (`chunks_to_move`). Un bloque lleno MUST NOT moverse. Una tabla en la que algún bloque de `<tabla>_vector_chunks00` no está guardado bajo su id (el rowid oculto distinto de su columna `rowid`) MUST quedar como está: sqlite-vec lee los vectores de un bloque por el primero y lo libera por la segunda, y una base escrita sólo por 0.1.9 los tiene iguales.

**Tests:** `fewer_holes_than_a_chunk_move_nothing`, `a_chunk_of_holes_moves_every_chunk_with_holes_but_the_newest`, `a_full_chunk_stays`, `a_partition_of_one_chunk_moves_nothing` y `a_table_whose_chunks_lost_their_rowids_is_left_alone` (`compaction.rs`).

### SC2. Mover un bloque no cambia ningún vector

Las filas vivas de un bloque MUST moverse en una sola transacción (`move_chunk`): se leen, se borran, y el bloque queda vacío y se libera; se reinsertan con el mismo `rowid`, el mismo vector y la misma partición, y caen en el bloque más nuevo. Un error a mitad MUST dejar el bloque, sus filas y sus vectores como estaban. Un bloque liberado desde que se planeó, o que ahora es el más nuevo de su partición, MUST quedar como está. Después de compactar, una partición que SC1 manda mover MUST tener ⌈vivos / tamaño del bloque de su tabla⌉ bloques, y una búsqueda MUST devolver los mismos ids en el mismo orden, salvo entre filas a la misma distancia exacta de la consulta, sean vectores idénticos o distintos: sqlite-vec recorre los bloques en orden y, en un empate exacto de distancia, gana la fila del bloque anterior, así que una fila movida puede quedar detrás de otra empatada con ella y, si el corte de `k` cae entre las dos, la otra puede entrar en su lugar. La compactación no conserva ese orden: para eso tendría que mover también cada fila empatada con una movida.

#### Escenario
- GIVEN una partición de docs con 3.000 pasajes, 2.000 de ellos reescritos por un reindexado
- WHEN se compacta
- THEN quedan ⌈3.000 / 128⌉ = 24 bloques, cada `rowid` vivo con su vector byte a byte, y las búsquedas de docs y de memorias devuelven lo mismo que antes

**Tests:** `a_compacted_partition_holds_no_more_chunks_than_it_needs`, `every_live_row_keeps_its_vector`, `a_search_answers_the_same_after_a_compaction`, `a_failed_move_leaves_the_chunk_as_it_was`, `a_partition_without_holes_is_left_as_it_is`, `the_memory_vectors_compact_too` y `a_second_compaction_moves_nothing` (`compaction.rs`).

### SC3. El mantenimiento compacta todos los días

La pasada de mantenimiento (`run_maintenance_once_at`, `crates/clawg-core/src/memory/upkeep/maintenance.rs`) MUST compactar las dos tablas, un bloque por llamada a la conexión, para que un save, una búsqueda o un hook esperen a lo sumo un bloque. Después MUST correr `optimize` sobre `project_doc_fts`, que lo deja en un solo segmento. Un error MUST registrarse y cortar sólo la tabla donde pasó; los bloques ya movidos quedan movidos. El evento `maintenance` lleva `moved_chunks` y `moved_rows` ([`specs/metrics`](../metrics/spec.md)). Las páginas que libera vuelven al disco en la misma pasada (SC6).

**Tests:** `a_pass_compacts_the_vector_tables`, `a_pass_merges_the_docs_text_index` y `a_maintenance_pass_is_an_event_with_what_it_did` (`maintenance.rs`).

### SC4. `clawg compact`

No hace falta correrlo: SC5 y SC6 devuelven el espacio solos. Queda como herramienta para hacerlo todo de una vez con el daemon detenido. `clawg compact [--profile P]` (`crates/clawg-cli/src/compact.rs`, `compact` en `compaction.rs`) MUST, con el daemon detenido y la base al día, igual que `clawg purge` (`open_to_rewrite`, `crates/clawg-core/src/memory/upkeep/secrets.rs`): compactar las dos tablas, correr `optimize` sobre `project_doc_fts` y `memory_fts`, y terminar con `VACUUM` y un checkpoint que vacía el WAL (`leave_no_old_copy`). Imprime cuántas filas movió de cuántos bloques, o que no movió ninguna (porque ningún bloque tenía huecos suficientes o porque SC1 dejó una tabla como está), y el tamaño de `memory.db` antes y después. Con el daemon corriendo MUST rechazarse sin escribir la base y decir que se lo pare con `clawg stop`. No escribe un snapshot antes: ningún contenido cambia, cada paso es atómico, y un snapshot sumaría una copia del tamaño de la base.

**Tests:** `compact_gives_the_holes_back_to_the_disk` (`compaction.rs`), `the_report_names_what_moved_and_both_sizes` y `the_report_says_when_nothing_moved` (`compact.rs`), `compact_refuses_while_the_daemon_runs` y `compact_on_a_compact_store_moves_nothing` (`crates/clawg-cli/tests/binary.rs`).

### SC5. La base devuelve sus páginas libres sola

`MemoryStore::open` (`crates/clawg-core/src/memory/store/db.rs`) MUST dejar `memory.db` en `auto_vacuum = INCREMENTAL`. Lo decide `vacuum_on_open` con el plan de esquema y el modo que lee:

- Una base nueva (`SchemaPlan::Fresh`) MUST fijar el modo antes de `journal_mode = WAL`, porque después de WAL ya no toma efecto. No reescribe nada y no escribe ningún snapshot.
- Una base existente en `NONE` MUST reescribirse una vez con `VACUUM`, después de sus migraciones y de su `pre-migration` si las había, y vaciar el WAL (`convert_to_incremental`); si un lector no deja vaciarlo, se avisa y lo vacía un checkpoint posterior. Sólo se intenta con el doble del tamaño de la base libre en el disco (`room_to_convert`), lo que el `VACUUM` en WAL escribe; con menos, o si no se puede leer el espacio libre, se avisa y el próximo arranque vuelve a mirar. Una reescritura que falla MUST NOT impedir que la base abra: se registra, el modo queda como estaba y el próximo arranque lo intenta de nuevo.
- Una base ya en `INCREMENTAL` o `FULL` MUST NOT reescribirse.

Los snapshots (`VACUUM INTO`) conservan el modo, y cualquier SQLite lo lee, así que un clawg anterior abre la base como siempre.

#### Escenario: alguien que empieza de cero
- GIVEN una carpeta sin `memory.db`
- WHEN se abre el store
- THEN la base queda en `INCREMENTAL` y en WAL, y `backups/` no tiene ningún snapshot

#### Escenario: una base de una versión anterior
- GIVEN una base en V31 con memorias y vectores
- WHEN se abre
- THEN se migra con su `pre-migration`, queda en `INCREMENTAL` y conserva cada memoria y cada vector

**Tests:** `what_an_open_does_with_the_vacuum_mode`, `a_conversion_waits_for_twice_the_store_free_on_disk`, `a_new_store_is_born_returning_its_free_pages`, `an_older_store_migrates_and_then_converts`, `an_empty_store_converts_without_a_snapshot` y `a_conversion_that_fails_leaves_the_store_as_it_was` (`db.rs`).

### SC6. El mantenimiento devuelve las páginas libres

En una base `INCREMENTAL`, la pasada de mantenimiento MUST, después de compactar (SC3), correr `PRAGMA incremental_vacuum` de a 2048 páginas por llamada a la conexión, hasta que la lista libre quede vacía. El evento `maintenance` lleva `returned_pages`, lo que se achicó el archivo ([`specs/metrics`](../metrics/spec.md)). Una base en otro modo MUST quedar para su próxima apertura (SC5). Un error MUST registrarse y cortar sólo este paso: las páginas quedan libres adentro del archivo, donde las escrituras las reutilizan.

**Tests:** `a_pass_gives_the_free_pages_back_to_the_disk` (`maintenance.rs`).

## Mensajes y actualización

### `clawg status` muestra el esquema sin daemon

Sin daemon, el JSON de `clawg status` MUST tener un bloque `store` (`store_block`, `crates/clawg-cli/src/status.rs:48`) con `state` (`missing`, `fresh`, `up_to_date`, `pending`, `newer`, `diverged` o `unreadable`), `db_version`, `binary_version` y un `message` cuando el estado impide arrancar. Con daemon, `store` MUST ser `null` (`main.rs:109`).

La lectura (`probe`, `backup.rs:506`) MUST hacerse sin lock, sin migrar y sin escribir, lo que incluye no dejar `memory.db-wal` ni `memory.db-shm`: sin `-wal`, la base se abre con la URI `immutable=1` (`open_for_probe` e `immutable_uri`, `backup.rs:528` y `:499`).

**Tests:** `a_stopped_daemon_reports_the_store_schema` y `a_store_that_would_open_carries_no_message` (`status.rs`); `probing_a_newer_store_reads_without_writing`, `probing_without_a_store_creates_none`, `probing_a_file_that_is_not_a_store_says_unreadable` e `immutable_uris_escape_what_a_uri_cannot_hold` (`backup.rs`).

### MCP nombra `clawg status` cuando el daemon no arrancó

Con `StartTimeout`, el texto de la herramienta MUST decir que clawg intentó arrancar su daemon y que `clawg status` muestra la causa (`crates/clawg-cli/src/mcp/server.rs:625-628`). Con `NotRunning` (autoarranque apagado) MUST seguir pidiendo `clawg serve`.

**Tests:** `a_daemon_that_did_not_start_points_at_status` (`server.rs`) y `a_tool_call_when_the_daemon_never_comes_up_gives_the_readable_error` (`mcp/mod.rs`).

### El instalador aborta si el daemon sigue vivo

Después de `clawg stop --profile prod`, `scripts/install.ps1` MUST ejecutar `clawg status --profile prod` con el binario anterior (`install.ps1:266`). Si sale con 0, MUST abortar antes de mover el binario, diciendo que el daemon sigue corriendo y que el binario no se reemplazó.

**Verificación:** manual en Windows; no hay PowerShell en Linux ni en CI.

## El log del daemon

### `serve.log` se rota al abrirse

`spawn_serve_at` (`crates/clawg-cli/src/client.rs:1383`), que usan el autoarranque del puente y `clawg update`, MUST abrir `<data>/logs/serve.log` en append con `serve_log::open` (`crates/clawg-cli/src/serve_log.rs:21`), que antes lo rota si su tamaño pasa de `SERVE_LOG_LIMIT` (10 MiB, `serve_log.rs:14`): `serve.log.1`, si existe, MUST pasar a `serve.log.2`, reemplazando el que hubiera, y `serve.log` MUST pasar a `serve.log.1`. Con el tamaño igual o menor, o sin `serve.log`, MUST NOT renombrar nada. La decisión de qué renombrar MUST ser una función pura del tamaño, el tope y la cantidad de ficheros (`rotation`, `serve_log.rs:57`). El daemon que corre MUST NOT rotar su log: sólo hereda el fichero, así que sus `panic` y lo que ONNX Runtime escribe en stderr van ahí, y un daemon que vive semanas puede pasar el tope hasta el próximo arranque.

Un fichero que otro proceso tiene abierto MUST poder rotarse, y lo que ese proceso escribe después MUST quedar en el fichero renombrado, en Unix y en Windows (`rotate`, `serve_log.rs:39`: se renombra, no se copia).

Si la rotación falla, MUST abrir `serve.log` igual, en append, y MUST escribir en él una línea que nombre la causa antes de lanzar el daemon (`open_with`, `serve_log.rs:27`).

Un `clawg serve` lanzado a mano escribe donde lo redirija quien lo lanza, sin rotación.

#### Escenario: el autoarranque rota
- GIVEN un home de prueba con un `serve.log` de más de `SERVE_LOG_LIMIT`
- WHEN un puente con autoarranque recibe una llamada
- THEN `serve.log.1` tiene el contenido viejo y `serve.log` empieza con la línea de arranque del daemon

#### Escenario: bajo el tope
- GIVEN un `serve.log` de `SERVE_LOG_LIMIT` bytes
- WHEN se decide la rotación
- THEN no se renombra nada

#### Escenario: tres ficheros
- GIVEN `serve.log` sobre el tope, `serve.log.1` y `serve.log.2`
- WHEN se rota
- THEN el viejo `serve.log.2` desaparece, `serve.log.1` pasó a `.2` y `serve.log` a `.1`

#### Escenario: otro escritor
- GIVEN `serve.log` sobre el tope y abierto en append por otro manejador
- WHEN se rota y ese manejador escribe
- THEN lo escrito queda en `serve.log.1`

**Tests:** `nothing_rotates_up_to_the_limit`, `a_log_under_the_limit_is_appended_to`, `over_the_limit_each_file_moves_one_place`, `rotating_keeps_three_files`, `a_file_open_for_writing_still_rotates`, `a_failed_rotation_is_written_to_the_log` (`serve_log.rs`); `an_autostart_rotates_a_full_serve_log` (`tests/binary.rs`).

### La primera línea del daemon nombra su versión

`clawg serve` MUST registrar como su primera línea, con nivel `info` y antes de resolver el directorio de datos o abrir el store, `clawg serve <versión> starting, profile <perfil>`, con ` (<dist_target>)` después de la versión cuando el binario lo lleva (`starting_line`, `crates/clawg-cli/src/daemon/serve.rs:376`, registrada en `serve.rs:108`). La versión y el `dist_target` MUST ser los de `build_info`, así que en un build de test los del sello. Vale también cuando el daemon escribe en la terminal. Así un `serve.log` que `update` comparte entre binarios dice qué versión escribió cada tramo, también el de un arranque que falló antes de escuchar.

#### Escenario: un build de release
- GIVEN la versión `0.50.0` y el `dist_target` `x86_64-unknown-linux-gnu`
- WHEN se arma la línea para `dev`
- THEN es `clawg serve 0.50.0 (x86_64-unknown-linux-gnu) starting, profile dev`

#### Escenario: un daemon lanzado a mano
- GIVEN un home de prueba
- WHEN arranca `clawg serve` con su stderr en un fichero
- THEN la primera línea del fichero nombra la versión del binario

**Tests:** `the_starting_line_names_the_version_and_the_build` (`daemon/serve.rs`); `a_daemon_names_its_version_first` y `an_autostart_rotates_a_full_serve_log` (`tests/binary.rs`).

## Archivos del workspace

### Escritura atómica de `workspace.md`

`regenerate_auto_section` (`crates/clawg-core/src/memory/retrieval/workspace.rs:108`) MUST escribir a un archivo temporal en el mismo directorio y hacer `rename` sobre `workspace.md` (`write_atomically`, `workspace.rs:482`). Si la escritura falla, `workspace.md` MUST quedar con su contenido anterior, sección USER incluida, y MUST NOT quedar ningún temporal.

#### Escenario
- GIVEN un `workspace.md` con una sección USER escrita a mano
- WHEN la escritura del temporal falla
- THEN `workspace.md` es idéntico al anterior y no queda ningún temporal

**Test:** `a_failed_workspace_write_leaves_the_previous_file_intact` (`workspace.rs`).

## El registro de movimientos

V21 MUST crear `memory_move` (`move_id`, `row_id`, `from_project`, `from_scope`, `to_project`, `to_scope`, `moved_at`) con un índice por `move_id`, sin clave foránea a `memory` (un `purge` no debe frenarse por un movimiento viejo) y sin tocar ninguna fila. Una base en V20 MUST abrir con el registro vacío y cada fila igual. La vuelta atrás del esquema es el snapshot `pre-migration`, o deshacer los movimientos y `DROP TABLE memory_move; DELETE FROM refinery_schema_history WHERE version = 21;`. El lote de [`specs/project`](../project/spec.md) R12 escribe antes el snapshot `pre-move` (`Reason::PreMove`).

**Test:** `a_database_from_the_previous_version_opens_with_an_empty_move_log` (`db.rs`), `published_migration_checksums_are_pinned` (`migrations.rs`), `snapshot_names_parse_back_to_their_reason` (`backup.rs`).

## El proyecto de origen

### HI1. V23

V23 MUST agregar a `memory` la columna nullable `origin_project`, un índice parcial sobre ella para las filas que la tienen, y un índice parcial sobre `created_by_ref` para las filas con `source = 'import'`. Migrar MUST NOT cambiar ninguna fila: toda fila anterior queda con `origin_project` NULL. Su checksum MUST quedar fijado con los demás.

#### Escenario: un store anterior
- GIVEN un store en V22 con filas de dos agentes, con y sin proyecto
- WHEN se abre con este clawg
- THEN cada fila tiene las mismas columnas que antes, `origin_project` es NULL y los dos índices existen

**Test:** `a_database_from_the_previous_version_opens_with_no_origin_project` (`crates/clawg-core/src/memory/store/db.rs`); `published_migration_checksums_are_pinned` (`crates/clawg-core/src/memory/store/migrations.rs`).

#### Vuelta atrás de V23

Un binario anterior a V23 MUST NOT abrir una base en V23: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`. Quitar V23 a mano no pierde ninguna fila salvo el proyecto de origen de lo importado: `DROP INDEX idx_memory_origin_project; DROP INDEX idx_memory_import_origin; ALTER TABLE memory DROP COLUMN origin_project; DELETE FROM refinery_schema_history WHERE version = 23;` (`crates/clawg-core/migrations/V23__origin_project.sql`).

## Los remotos y lo que reemplaza una unión

V24 MUST crear `project_remote` (`remote` como clave primaria, `project_id`, `created_at`) y `memory_move_supersede` (`move_id`, `row_id`, `superseded_by`, `from_status`, `from_superseded_by`, `from_cause`, con un índice por `move_id`), y un índice de `project` por `root_path`, sin tocar ninguna fila. Una base en V23 MUST abrir con las dos tablas vacías y cada fila de `memory` y de `project` igual. La vuelta atrás del esquema es el snapshot `pre-migration`, o deshacer las uniones y `DROP INDEX idx_project_root; DROP TABLE memory_move_supersede; DROP TABLE project_remote; DELETE FROM refinery_schema_history WHERE version = 24;`. Un registro que une filas escribe antes el snapshot `pre-rekey` (`Reason::PreRekey`; [`specs/project`](../project/spec.md) R17).

**Test:** `a_database_from_the_previous_version_opens_with_no_remote_recorded` (`db.rs`), `published_migration_checksums_are_pinned` (`migrations.rs`).

## El diario de los imports

### IU6. V26

V26 (`crates/clawg-core/migrations/V26__import_journal.sql`) MUST agregar sólo las cuatro tablas del diario y sus índices por número, sin claves foráneas, y MUST NOT tocar ninguna fila. Sin claves foráneas porque `purge` borra filas para siempre sin pasar por el diario, y un import viejo no debe frenarlo:

| Tabla | Columnas | Índice |
|---|---|---|
| `memory_import` | `import_id` (clave primaria), `started_at`, `finished_at`, `source`, `snapshot` | la clave primaria |
| `memory_import_row` | `import_id`, `row_id`, `update_count`, `deleted_at`, `supersede_cause` | `idx_memory_import_row` (`import_id`, `row_id`) |
| `memory_import_supersede` | `import_id`, `row_id`, `superseded_by`, `from_status`, `from_superseded_by`, `from_cause` | `idx_memory_import_supersede` (`import_id`) |
| `memory_import_extra` | `import_id`, `kind` (`fill`, `pair`, `derivation`, `piece`, `project` o `remote`), `a`, `b`, `value` | `idx_memory_import_extra` (`import_id`) |

Una base en V25 MUST abrir con V26 con cada fila de `memory` como estaba y las cuatro tablas vacías, después de la copia `pre-migration`. Qué escribe cada import en el diario y cómo lo lee el deshacer está en [`specs/portability`](../portability/spec.md) (IU1 a IU3). `pre-undo` (`Reason::PreUndo`) MUST ir y volver como nombre de snapshot: es el que escribe `clawg import --undo` antes de escribir (IU2), y la poda conserva el más nuevo como el de cada motivo automático.

#### Escenario: un store anterior
- GIVEN un `memory.db` migrado hasta V25, con una fila importada de otra herramienta
- WHEN se abre con `MemoryStore::open`
- THEN la fila tiene las mismas columnas que antes y las cuatro tablas del diario están vacías

**Tests:** `a_store_from_before_the_import_journal_keeps_its_rows` (`crates/clawg-core/src/memory/store/db.rs`); la fila 26 de `published_migration_checksums_are_pinned` (`migrations.rs`); `snapshot_names_parse_back_to_their_reason` (`backup.rs`).

#### Vuelta atrás de V26

Un binario anterior a V26 MUST NOT abrir una base en V26: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`. Quitar V26 a mano no pierde ninguna fila de memoria, sólo el diario, y con él la forma de deshacer los imports hechos desde la migración, que quedan con su snapshot `pre-import`: `DROP TABLE memory_import_extra; DROP TABLE memory_import_supersede; DROP TABLE memory_import_row; DROP TABLE memory_import; DELETE FROM refinery_schema_history WHERE version = 26;`. Un deshacer se revierte con su snapshot `pre-undo`.

## Los proyectos y sus carpetas

### PL1. V27

V27 (`crates/clawg-core/migrations/V27__project_registry.sql`) MUST:

- renombrar `project` a `project_path` sin cambiar ningún valor ni índice, y agregarle `project_id`, `remote`, `root_commit` y `git_stamp`, NULL por defecto, con el índice parcial `idx_project_path_root_commit` sobre las filas con `root_commit`;
- crear `project` (`id` clave primaria, `name`, `born` sin `CHECK`, `reviewed` con 0 por defecto, `created_at`) y `project_suggestion` (`project_id`, `other_id`, `reason`, `created_at`, `answer`, `answered_at`), con el índice único `idx_project_suggestion_pair` sobre `(min(project_id, other_id), max(project_id, other_id))`;
- rellenar `project` con un proyecto `migrated`, revisado, por cada id con filas en `memory`, `episodic_trajectory` o `procedural_skill` (borradas incluidas) o en `project_remote`, y las columnas nuevas de las carpetas, como dice [`specs/project`](../project/spec.md) PL1;
- crear los disparadores `memory_project_ai` y `memory_project_au`, que dan un proyecto `adopted` a cada id nuevo que se escribe en `memory` (PL2). Usan `NOT EXISTS` y no `INSERT OR IGNORE`, porque la cláusula de conflicto de la sentencia que dispara reemplaza la de adentro.

MUST NOT cambiar ninguna fila de `memory`, `episodic_trajectory`, `procedural_skill` ni `project_remote`. `born` no lleva `CHECK`: vienen otras formas de nacer, y un `CHECK` no se amplía sin reconstruir la tabla. Su checksum MUST quedar fijado con los demás.

#### Escenario: un store anterior
- GIVEN un store en V26 con dos raíces que comparten un remoto, dos raíces cuyo hash choca, un camino con dos carpetas, un proyecto con dos remotos atados, filas en las tres tablas, un `project_id` de `memory` sin carpeta y un id que sólo nombran `memory_move`, `project_rekey` y `synthesis_review`
- WHEN se abre con este clawg
- THEN hay una copia `pre-migration`, `project_path` tiene las filas de la `project` de antes con los mismos valores, y las filas de las tres tablas y de `project_remote` no cambian
- AND cada id con filas o con remoto tiene un proyecto `migrated`, revisado y con el nombre de su id, y el id que sólo nombran los registros no tiene ninguno
- AND `project_path.remote` está lleno sólo en las carpetas con un único remoto atado

**Tests:** `a_database_from_the_previous_version_opens_with_a_project_for_every_id_in_use` (`crates/clawg-core/src/memory/store/db.rs`); la fila 27 de `published_migration_checksums_are_pinned` (`migrations.rs`).

#### Vuelta atrás de V27

Un binario anterior a V27 MUST NOT abrir una base en V27: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`, que `clawg update` restaura en el proceso. Quitar V27 a mano conserva lo guardado después; con un `sqlite3` 3.35 o más nuevo y el daemon parado: `DROP TRIGGER memory_project_ai; DROP TRIGGER memory_project_au; DROP TABLE project_suggestion; DROP TABLE project; DROP INDEX idx_project_path_root_commit; ALTER TABLE project_path DROP COLUMN git_stamp; ALTER TABLE project_path DROP COLUMN root_commit; ALTER TABLE project_path DROP COLUMN remote; ALTER TABLE project_path DROP COLUMN project_id; ALTER TABLE project_path RENAME TO project; DELETE FROM refinery_schema_history WHERE version = 27;`. Se pierden los nombres que el usuario puso, las sugerencias y las huellas. Las carpetas que agregaron una mudanza o una contradicción son filas que un binario anterior lee como las de R20: una raíz vinculada por mudanza vuelve a leerse con su propio id, y sus memorias quedan bajo el proyecto viejo, que se alcanza con `all_projects` o con `clawg projects move`.

## La lápida y el diario de las uniones

### PL11. V28

V28 (`crates/clawg-core/migrations/V28__project_merge.sql`) MUST:

- agregar a `project` `merged_into` y `merged_at`, NULL por defecto, con el índice parcial `idx_project_merged_into` sobre las filas con `merged_into`;
- crear `project_merge` (`merge_id` clave primaria, `source`, `target`, `move_id`, `snapshot`, `merged_at`, `undone_at`, `undo_move_id`), una fila por unión;
- crear `project_merge_change` (`merge_id`, `kind`, `a`, `b`), con el índice `idx_project_merge_change` por `merge_id` y sin `CHECK` sobre `kind`, como aprendió V26: un `CHECK` no se amplía sin reconstruir la tabla.

MUST NOT cambiar ninguna fila. Las filas de `memory` de una unión van en `memory_move` y `memory_move_supersede` bajo su `move_id`; el resto, con lo que había antes, en `project_merge_change` (`tombstoned`, `review`, `review_target`, `folder`, `remote`, `tombstone`, `suggestion`, `reviewed`, `workspace`; `trajectory` y `skill` se escribieron hasta V32, que las retira, [RL2](../project/spec.md#rl2-los-diarios-de-proyectos-nombran-las-filas-migradas)). Su checksum MUST quedar fijado con los demás. Una unión escribe antes el snapshot `pre-merge` (`Reason::PreMerge`) y su deshacer, `pre-undo`; la poda conserva el más nuevo de cada uno.

#### Escenario: un store anterior
- GIVEN un store en V27 con proyectos, carpetas, remotos, sugerencias, revisiones de `synthesize` y filas en las tres tablas
- WHEN se abre con este clawg
- THEN hay una copia `pre-migration`, ninguna fila cambió, ningún proyecto tiene `merged_into` y los dos diarios están vacíos

**Tests:** `a_database_from_the_previous_version_opens_with_every_project_live` (`crates/clawg-core/src/memory/store/db.rs`); la fila 28 de `published_migration_checksums_are_pinned` (`migrations.rs`).

#### Vuelta atrás de V28

Un binario anterior a V28 MUST NOT abrir una base en V28: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`. Para quitar V28 a mano conservando lo guardado después, primero hay que deshacer cada unión con `clawg projects merge --undo N`: si no, cada lápida pasa a ser un proyecto vivo y vacío, sus filas siguen en el destino y un puente con su id escribe bajo ella. Después, con un `sqlite3` 3.35 o más nuevo y el daemon parado: `DROP TABLE project_merge_change; DROP TABLE project_merge; DROP INDEX idx_project_merged_into; ALTER TABLE project DROP COLUMN merged_at; ALTER TABLE project DROP COLUMN merged_into; DELETE FROM refinery_schema_history WHERE version = 28;`. Una unión sola se revierte con su `--undo` o con su snapshot `pre-merge`.

## La marca de borrado y su diario

### PL21. V29

V29 (`crates/clawg-core/migrations/V29__project_delete.sql`) MUST:

- agregar a `project` `deleted_at`, NULL por defecto;
- crear `project_delete` (`delete_id` clave primaria, `project_id`, `with_memories`, `code`, `snapshot`, `deleted_at`, `undone_at`, `purged_at`), una fila por borrado, con el índice `idx_project_delete_project`;
- crear `project_delete_row` (`delete_id`, `tbl`, `row_id`, `deleted_at`), con el índice `idx_project_delete_row` por `delete_id`: cada fila del conjunto de un borrado con el `deleted_at` que tenía antes (NULL si la borró el borrado). Las columnas llevan tipos, a diferencia de `project_merge_change`, para que el `--undo` y la purga busquen por id con un índice y sin un `CAST`;
- crear `project_delete_folder` (`delete_id`, `root_id`), con el índice `idx_project_delete_folder`: las carpetas a las que el borrado les bajó `index_docs`;
- reemplazar los disparadores `memory_project_ai` y `memory_project_au`, que conservan su `INSERT … WHERE NOT EXISTS` de V27 y suman el `UPDATE project SET deleted_at = NULL, reviewed = 0` del proyecto borrado que recibe una fila viva, y crear `memory_project_restored`, `AFTER UPDATE OF deleted_at ON memory` cuando una fila con `project_id` pasa de borrada a viva (V8 no tiene un disparador para esa transición, y el `UPDATE OF project_id` de V27 no la ve).

La fila de un proyecto borrado no se borra: sus filas borradas siguen bajo su id, `undelete` restaura en él sin que ningún disparador lo adopte, y el `--undo` necesita su nombre, su origen y su fecha. `project` no lleva `delete_id`: el borrado abierto de un proyecto se busca por el índice de `project_delete.project_id`, y un proyecto puede borrarse, volver al usarse y borrarse otra vez. MUST NOT cambiar ninguna fila: un store en V28 abre con todos sus proyectos sin `deleted_at` y los tres diarios vacíos, con una copia `pre-migration`. Su checksum MUST quedar fijado con los demás. Un borrado de proyecto con sus filas escribe antes el snapshot `pre-delete` (`Reason::PreDelete`) y su deshacer, `pre-undo`; la poda conserva el más nuevo de cada uno (`Reason::ALL`).

#### Escenario: un store anterior
- GIVEN un store en V28 con proyectos vivos, una lápida, carpetas, remotos y filas vivas y borradas en las tres tablas
- WHEN se abre con este clawg
- THEN hay una copia `pre-migration`, ninguna fila cambió y ningún proyecto tiene `deleted_at`
- AND un save bajo un id que `project` no conoce lo adopta como antes

**Tests:** `a_database_from_the_previous_version_opens_with_no_project_deleted` (`crates/clawg-core/src/memory/store/db.rs`, sembrado con `seed_on_disk(dir, Some(28))`); la fila 29 de `published_migration_checksums_are_pinned` (`migrations.rs`); los de los disparadores en `project_delete.rs`.

#### Vuelta atrás de V29

Un binario anterior a V29 MUST NOT abrir una base en V29: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`. Para quitar V29 a mano conservando lo guardado después, primero hay que deshacer cada borrado abierto con `clawg projects delete --undo N`: si no, un proyecto borrado vuelve a listarse, con sus filas borradas y su `index_docs` en 0; y un borrado ya purgado no se deshace, así que su proyecto vuelve a listarse vacío. Después, con un `sqlite3` 3.35 o más nuevo y el daemon parado: `DROP TRIGGER memory_project_restored; DROP TRIGGER memory_project_ai; DROP TRIGGER memory_project_au;` y volver a crear los dos disparadores de V27 con su texto (`V27__project_registry.sql`), `DROP TABLE project_delete_folder; DROP TABLE project_delete_row; DROP TABLE project_delete; ALTER TABLE project DROP COLUMN deleted_at; DELETE FROM refinery_schema_history WHERE version = 29;`. Un borrado solo se revierte con su `--undo` o con su snapshot `pre-delete`; una purga, sólo con un snapshot, que guarda justo el texto que se quería sacar.

## Las subcarpetas declaradas

### PL43. V30

V30 (`crates/clawg-core/migrations/V30__project_subfolder.sql`) MUST crear `project_subfolder` (`parent_id`, `subpath`, `project_id`, `created_at`), con la clave primaria `(parent_id, subpath)` y el índice `idx_project_subfolder_project` por `project_id`. Una fila dice que, en el proyecto `parent_id` de un repositorio, lo que se trabaja dentro de `subpath` (relativo a la cima del checkout, con sus componentes unidos por `/`) va al proyecto `project_id`. Las dos columnas se leen por `canonical`, así que una unión no reescribe ninguna fila. MUST NOT cambiar ninguna fila ni ninguna otra tabla: `project_remote` y `project_path` quedan como están, y un store en V29 abre sin declaraciones, con una copia `pre-migration`. Su checksum MUST quedar fijado con los demás.

#### Escenario: un store anterior
- GIVEN un store en V29 con proyectos vivos, una lápida, un proyecto borrado con su borrado abierto, dos clones de un remoto, un camino con dos carpetas, filas vivas y borradas en las tres tablas y una sugerencia pendiente
- WHEN se abre con este clawg
- THEN hay una copia `pre-migration`, ninguna fila cambió y `project_subfolder` existe y está vacía

**Tests:** `a_database_from_the_previous_version_opens_with_no_subfolder_declared` (`crates/clawg-core/src/memory/store/db.rs`, sembrado con `seed_on_disk(dir, Some(29))`); la fila 30 de `published_migration_checksums_are_pinned` (`migrations.rs`).

#### Vuelta atrás de V30

Un binario anterior a V30 MUST NOT abrir una base en V30: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`. Una declaración no movió filas, así que no hay nada que deshacer antes. Para quitar V30 a mano, con el daemon parado: `DROP TABLE project_subfolder; DELETE FROM refinery_schema_history WHERE version = 30;`. Desde ahí, lo que se guarde desde una subcarpeta va al proyecto del repositorio, y lo guardado en un subproyecto queda bajo su id: se alcanza con `project` o con `all_projects`, o se une con `clawg projects merge`.

## El diario del registro de un import

### PL53. V31

V31 (`crates/clawg-core/migrations/V31__import_registry.sql`) MUST crear `memory_import_registry` (`import_id`, `kind`, `a`, `b`, `value`), sin `CHECK` sobre `kind`, con el índice `idx_memory_import_registry` por `import_id`: lo que un import agregó al registro de proyectos, que su `--undo` retira (`project`, el proyecto que creó; `revived`, el proyecto borrado que hizo volver, con el `deleted_at` que tenía; `suggestion`, la sugerencia que dejó; `subfolder`, la declaración que escribió). Y MUST crear `idx_memory_created_at` sobre `memory (created_at)`, sin predicado, porque la fila de un export que se importa otra vez se busca por su fecha en cualquier proyecto, borrada o no (`PRESENT_ELSEWHERE_SQL`). MUST NOT cambiar ninguna fila ni ninguna otra tabla: `memory_import_extra` queda con su `CHECK` y sus filas, y sus tipos siguen diciendo lo mismo. Un store en V30 abre con sus imports como estaban, con una copia `pre-migration`. Su checksum MUST quedar fijado con los demás.

#### Escenario: un store anterior
- GIVEN un store en V30 con un import anotado (filas insertadas, una reemplazada, un vínculo rellenado, una carpeta y un remoto), un proyecto borrado con su borrado abierto, una lápida, una declaración y filas vivas y borradas en las tres tablas
- WHEN se abre con este clawg
- THEN hay una copia `pre-migration`, ninguna fila cambió, `memory_import_registry` existe y está vacía, e `idx_memory_created_at` existe
- AND `clawg import --undo N` de ese import retira lo que su diario anotó, como antes de V31

**Tests:** `a_database_from_the_previous_version_opens_with_its_imports_as_they_were` (`crates/clawg-core/src/memory/store/db.rs`, sembrado con `seed_on_disk(dir, Some(30))`); la fila 31 de `published_migration_checksums_are_pinned` (`migrations.rs`).

#### Vuelta atrás de V31

Un binario anterior a V31 MUST NOT abrir una base en V31: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`. Para quitar V31 a mano, con el daemon parado: `DROP TABLE memory_import_registry; DROP INDEX idx_memory_created_at; DELETE FROM refinery_schema_history WHERE version = 31;`. Desde ahí, el `--undo` de un import hecho con V31 retira sus filas, carpetas y remotos, y deja lo que agregó al registro (los proyectos que creó, las sugerencias y las declaraciones), que se quita a mano con `clawg projects merge`, `clawg projects keep-apart`, `clawg projects locate --subfolder` o `clawg projects delete`.

## El idioma de cada fila

### LP4. El detector

`clawg_core::memory::language::detect` (`crates/clawg-core/src/memory/retrieval/language.rs:88`) MUST ser una función pura de un texto que devuelve `en`, `es` o «indeciso». MUST ignorar los bloques y spans de código, las URL, las rutas y los identificadores (palabras con dígitos, `_`, `::`, `.` interno o mayúsculas internas), y decidir por palabras funcionales de cada idioma y por las marcas del español (`ñ`, `¿`, `¡`, vocales con tilde). Con menos de `MIN_EVIDENCE` (3) puntos MUST dar «indeciso», salvo que la evidencia sea de un idioma solo y el texto tenga `TERSE_PROSE` (8) palabras de prosa o más, y entonces alcanza un punto (`language.rs:58-64`): las notas técnicas escuetas casi no traen palabras funcionales.

#### Escenario: prosa y código
- WHEN el texto es un párrafo en español, uno en inglés, un bloque de código, un identificador suelto, una ruta o tres palabras
- THEN da `es`, `en`, indeciso, indeciso, indeciso e indeciso

#### Escenario: identificadores en prosa
- WHEN un párrafo en español nombra `content_hash`, `MemoryStore::open` y `crates/clawg-core/src/memory/store/db.rs`
- THEN da `es`

**Test:** `spanish_prose_is_spanish`, `english_prose_is_english`, `code_paths_and_identifiers_are_undecided`, `a_short_text_is_undecided`, `identifiers_in_spanish_prose_do_not_make_it_english`, `a_mixed_text_follows_its_prose` y `a_terse_note_with_evidence_of_one_language_alone_is_that_language` (`language.rs`).

### LP5. `memory.lang`

V22 (`crates/clawg-core/migrations/V22__memory_lang.sql`) MUST agregar a `memory` la columna `lang` (NULL o `en`, `es`, `und`, con un `CHECK`), el índice parcial `idx_memory_lang` sobre las filas vivas y `idx_memory_lang_unset` sobre las filas sin clasificar, sin cambiar ninguna fila. Ningún trigger de `memory` lee la columna. Cada fila que inserten el save (`PreparedRow`) y la importación MUST llevar el idioma que `detect` da sobre su propio texto ya enmascarado (`und` si indeciso; `column_value`, `language.rs:119`). El mantenimiento MUST clasificar las filas con `lang` NULL, borradas incluidas, por tandas de a lo sumo 500 (`LANG_BATCH`, `crates/clawg-core/src/memory/upkeep/maintenance.rs:160`), cada una en su transacción, sin cambiar `content`, `content_hash`, `last_modified_at`, `update_count` ni `memory_fts`, hasta que no quede ninguna (`classify_languages`, `maintenance.rs:168`). MUST NOT tocar `episodic_trajectory` ni `procedural_skill`.

V35 (`crates/clawg-core/migrations/V35__memory_lang_every_status.sql`) MUST rehacer `idx_memory_lang` sobre `(lang, deleted_at)` y todas las filas no borradas, con cualquier `status`, sin cambiar ninguna fila. La cuenta de filas de un idioma con la que el filtro de términos comunes mide cada término (`rows_written_in`, `crates/clawg-core/src/memory/store/fts_vocabulary.rs`) cuenta también las versiones `superseded`, como las guarda `memory_fts`, y MUST leerse sólo del índice, sin recorrer `memory`; la cuenta de saves de `count_saves_in` MUST seguir leyendo el índice. La vuelta atrás es la definición de V22: `DROP INDEX idx_memory_lang; CREATE INDEX idx_memory_lang ON memory (lang) WHERE deleted_at IS NULL AND status IN ('active', 'disputed'); DELETE FROM refinery_schema_history WHERE version = 35;`.

#### Escenario: una base anterior
- GIVEN una base en V21 con filas en los dos idiomas, sin autor, con claves, borradas y reemplazadas
- WHEN la abre `MemoryStore::open`
- THEN escribe el snapshot `pre-migration`, cada fila sigue igual y alcanzable, y `lang` es NULL en todas

#### Escenario: el relleno
- WHEN corre el mantenimiento sobre esa base
- THEN cada fila tiene `lang`, y su `content`, `content_hash`, `last_modified_at`, `update_count` y el índice de texto son los de antes

#### Escenario: un save y sus piezas
- WHEN se guarda un texto en español de tres piezas
- THEN cada pieza tiene `lang = 'es'`

**Test:** `a_store_from_before_the_language_column_keeps_its_rows_and_gains_it` (`db.rs`); `published_migration_checksums_are_pinned` con V22 (`migrations.rs`); `a_save_records_the_language_of_each_row` (`store_insert.rs`); `the_maintenance_pass_classifies_rows_without_a_language` y `classifying_leaves_content_and_modification_alone` (`maintenance.rs`); `counting_by_language_uses_its_index` (`language.rs`, el plan de consulta sin `TEMP B-TREE` ni `SCAN memory`); `the_rows_in_a_language_are_counted_from_an_index` (`fts_vocabulary.rs`, el índice de cobertura) y la fila de V35 en `published_migration_checksums_are_pinned`. La migración por `clawg update` la recorren los escenarios de `tests/binary.rs` sobre un store con migraciones pendientes, que ahora llegan a V22; no hay uno propio desde V21.

#### Vuelta atrás de V22

Un binario anterior a V22 MUST NOT abrir una base en V22: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`, que `clawg update` restaura sola si el binario viejo se niega ([`specs/self-update`](../self-update/spec.md)). Quitar V22 a mano no pierde ninguna fila: `DROP INDEX idx_memory_lang; DROP INDEX idx_memory_lang_unset; ALTER TABLE memory DROP COLUMN lang; DELETE FROM refinery_schema_history WHERE version = 22;` (SQLite no borra una columna indexada).

## Las tablas que retira V32

### RL1. V32

V32 (`crates/clawg-core/migrations/V32__retire_legacy_kinds.sql`) MUST escribir, por cada fila de `episodic_trajectory` o `procedural_skill`, viva o borrada, una fila migrada en `memory`, con un id nuevo mayor que todo id que `memory` haya dado, `memory_type = 'semantic_fact'` y `source` igual al nombre de su tabla. Cada columna de la fila vieja MUST quedar en la columna de `memory` del mismo nombre, en `source_session_id` (`session_id` de una trayectoria) o en una línea del texto, y `content_hash` MUST ser el hash del texto, como lo calcula un save.

Una fila viva MUST quedar con el vector de su tabla, si tenía, y en el índice de texto. Una borrada MUST quedar con su `deleted_at`, sin vector y fuera del índice de texto.

`superseded_by`, cada id de `disputed_against` y cada id de `source_trajectory_ids` MUST nombrar el id nuevo de la fila a la que apuntaban; uno que no nombra ninguna fila de su tabla MUST quitarse. Una fila migrada `superseded` con reemplazante MUST tener `supersede_cause = 'verdict'`, y cada id que una disputada nombra MUST ser un par `escalated`, como V17 y V15 hicieron con las filas de `memory`.

`legacy_kind_move` MUST tener una fila `(tbl, old_id, new_id)` por cada fila migrada. Después MUST NOT quedar `episodic_trajectory`, `procedural_skill`, `episodic_vectors`, `procedural_vectors` ni sus tablas sombra. Ninguna fila de `memory` que ya estaba, y ningún proyecto, MUST cambiar.

#### Escenario: base de la versión anterior
- GIVEN una base en V31 con una fila de `memory`, una trayectoria viva con vector, una reemplazada por otra, una borrada, una habilidad viva disputada contra otra que cita dos trayectorias, una de ellas inexistente, y un proyecto borrado
- WHEN se abre con la versión nueva
- THEN cada fila vieja está en `memory` como dice RL1, una búsqueda encuentra cada fila viva por su texto y por su vector, la borrada no aparece, el índice de texto tiene exactamente las filas vivas, la fila de `memory` y el proyecto borrado siguen igual, y no queda ninguna de las cuatro tablas

**Test:** `trajectories_and_skills_move_to_memory_and_their_tables_go` (`crates/clawg-core/src/memory/store/migrations.rs`); el checksum de V32 en `published_migration_checksums_are_pinned`.

#### Vuelta atrás de V32

Un binario anterior a V32 MUST NOT abrir una base en V32: la rechaza sin tocarla con `SchemaNewer`, y la vuelta atrás es la copia `pre-migration`, que `clawg update` restaura sola si el binario viejo se niega ([`specs/self-update`](../self-update/spec.md)).

### RL4. Nadie más lee las tablas

Ningún archivo de `crates/*/src` MUST nombrar `episodic_trajectory`, `procedural_skill`, `episodic_vectors` ni `procedural_vectors` fuera de sus tests, salvo `portability/export.rs`, que cuenta las filas viejas de una base que todavía no migró ([`specs/portability`](../portability/spec.md), RL9). Mantenimiento, el registro, la unión, el borrado, la purga y la deshechura de proyectos e importaciones, `inspect` y el espacio de trabajo MUST leer y escribir sólo `memory`. `TableKind` y `MemoryKind` MUST NOT existir. La búsqueda, con un solo KNN, está en [`specs/retrieval`](../retrieval/spec.md), RL4.

**Test:** `no_production_code_names_the_retired_tables` (`crates/clawg-cli/tests/conventions.rs`).

## El límite del almacenamiento

La conexión de SQLite, sus errores y la superficie de `memory` son del núcleo (`clawg-core`). Los otros crates piden lo que necesitan por funciones del núcleo.

Términos:

- **Otro crate:** `clawg-cli`, `clawg-eval` o un test de integración de `crates/*/tests/`.
- **Código de producción** de un archivo de `src/`: sus líneas antes del primer `#[cfg(test)]` seguido de una línea `mod <nombre> {`. Un `#[cfg(test)]` seguido de `mod <nombre>;`, que declara un módulo en otro archivo, no corta el código de producción.
- **Una falla de almacenamiento:** un error de SQLite, de la conexión de `tokio-rusqlite` o de una migración de refinery.

### SB1. El código de los otros crates no llega a la conexión

El código de producción de `crates/clawg-cli/src` y de `crates/clawg-eval/src` MUST NOT contener `rusqlite` ni `.conn` seguido de un carácter que no pueda seguir en un identificador. Así, `.connect_timeout` y `.conn_for_test()` no cuentan.

#### Escenario: un módulo de tests en otro archivo
- GIVEN un fuente con `#[cfg(test)]` y `mod helpers;` en sus primeras líneas, y una línea que nombra `rusqlite` más abajo, fuera de todo módulo de tests
- WHEN se separa su código de producción
- THEN esa línea es de producción, con fin de línea LF y con CRLF

**Tests:** `no_production_code_outside_core_reaches_the_connection` y `a_test_module_in_another_file_does_not_end_the_production_code` (`crates/clawg-cli/tests/conventions.rs`); `reaches_the_connection_tells_the_field_from_longer_names`, en el mismo archivo, comprueba qué cuenta como acceso.

### SB2. La conexión es del núcleo

`MemoryStore::conn` (`crates/clawg-core/src/memory/store/db.rs:156`) MUST ser `pub(crate)`. Desde otro crate, la conexión MUST alcanzarse sólo con `MemoryStore::conn_for_test()` (`db.rs:280`), compilado sólo con `cfg(any(test, feature = "testing"))`. Sólo un `[dev-dependencies]` enciende `testing`, y `only_dev_dependencies_turn_on_the_test_stand_ins` lo comprueba.

#### Escenario
- GIVEN un crate que usa `clawg_core` sin `testing`
- WHEN lee `store.conn`, y en otra función llama a `store.probe_wait()`
- THEN la primera no compila (E0616, campo privado) y la segunda sí

**Tests:** los dos doctests de `MemoryStore` (`crates/clawg-core/src/memory/store/db.rs`), uno normal y uno `compile_fail,E0616`; `only_dev_dependencies_turn_on_the_test_stand_ins` (`crates/clawg-cli/tests/conventions.rs`). Un `rustdoc` estable no comprueba el código `E0616`; sólo lo hace uno nightly.

### SB4. Cerrar dice si cerró

`MemoryRuntime::close` (`crates/clawg-core/src/runtime.rs:363`) MUST devolver `Result<(), StorageError>`: `Ok` cuando la conexión cerró o ya estaba cerrada, y la falla de SQLite al cerrar cuando no.

- `clawg serve` MUST registrar esa falla con una línea `warn` que dice que SQLite reproduce lo que quede al abrir, y seguir saliendo (`crates/clawg-cli/src/daemon/serve.rs:327`).
- `rag-eval` (`release`) y `revision-eval` MUST cerrar con `close` y terminar con `RunError::Close` cuando falla, con la falla como texto.
- `conflict-eval` MUST devolver esa falla como su error.
- Un camino que ya devuelve otro error MUST seguir devolviendo ese error.

#### Escenario
- GIVEN un runtime abierto en un directorio temporal
- WHEN se cierra dos veces
- THEN las dos veces es `Ok`, y una llamada al store después es `Err(MemoryError::Storage(_))`

**Tests:** `a_runtime_closes_and_says_so` (`crates/clawg-core/tests/public_api.rs`); `closing_after_the_shutdown_leaves_no_wal_beside_the_store` (`crates/clawg-core/tests/shutdown.rs`).

### SB5. Una sola variante de almacenamiento

Una falla de almacenamiento que llega a otro crate dentro de un `MemoryError` MUST ser `MemoryError::Storage(StorageError)` (`crates/clawg-core/src/memory/store/error.rs`). Una función que sólo puede fallar por el almacenamiento (`close`, `own_folder_count`) MAY devolver el `StorageError` solo.

- `MemoryError` MUST NOT tener una variante con un tipo de `rusqlite`, `tokio_rusqlite` o `refinery`, ni directo ni dentro de un tipo que envuelva. Sus variantes son `Storage`, `Internal`, `WorkspaceIo`, `StoreInUse`, `SchemaNewer`, `SchemaDiverged`, `Backup`, `Purge`, `DataDir` y `StoreLockIo`.
- `StorageError` MUST ser opaco: sin campos públicos y sin métodos públicos más allá de `Display`, `Debug` y `std::error::Error`, y se convierte desde los errores de `rusqlite`, de `tokio_rusqlite` y de `refinery`.
- Los otros errores de `memory` que otro crate alcanza y llevan una falla de almacenamiento MUST llevar un `StorageError`:
  - la causa (`source`) de `BackupError::Snapshot`;
  - `DocIndexError::Store`;
  - `ExportError::Storage`.

#### Escenario
- GIVEN un store cerrado
- WHEN otro crate le hace una llamada
- THEN recibe `MemoryError::Storage(_)`, y un `match` sin comodín sobre `MemoryError` nombra sólo las variantes de arriba

**Tests:** `a_call_on_a_closed_store_fails_with_a_storage_error` y `memory_error_tells_apart_what_another_crate_handles` (`crates/clawg-core/tests/public_api.rs`).

### SB6. Cada falla se muestra con su texto

Cada falla de almacenamiento MUST mostrarse con este texto, que llega tal cual a las respuestas del daemon y a la línea de comandos:

| Falla | Texto |
|---|---|
| Un error de SQLite como `MemoryError` | `SQLite error: <causa>` |
| Una falla de la conexión de `tokio-rusqlite` como `MemoryError` (por ejemplo, `probe_wait`) | `Memory DB connection error: <causa>` |
| Una conexión cerrada en `get_memory_core` | `memory backend channel error: connection closed during get_memory_core` |
| Una conexión cerrada en `count_saves_in` | `memory backend channel error: language count: ConnectionClosed` |
| Una conexión cerrada en `rename_project` | `memory backend channel error: ConnectionClosed` |
| Una migración fallida | `Migration failed: <causa>`, o `SQLite error: connection closed during migration` con la conexión cerrada |
| `BackupError::Snapshot` | `could not write the snapshot <ruta>: <causa>` |
| `DocIndexError::Store` | `documentation index store error: <causa>` |
| `ExportError::Storage` | `sqlite error: <causa>` |

La causa MUST ser la que da `rusqlite`, `tokio-rusqlite` o refinery, sin un encabezado más: el `StorageError` la muestra sola y cada envoltorio pone el suyo. Las tres redacciones de una conexión cerrada son las de `ClosedAs` (`During`, `Named` y `AsIs`), y cada llamada conserva la suya.

**Tests:**
- `each_storage_failure_keeps_its_text` (`crates/clawg-core/src/memory/store/error.rs`), sobre un store cerrado.
- `a_failed_migration_keeps_its_text` (`crates/clawg-core/src/memory/store/db.rs`): una migración rota y `run_migrations` sobre una conexión cerrada.
- `a_snapshot_in_a_transaction_says_why_it_failed` (`crates/clawg-core/src/memory/store/backup.rs`).
- `a_store_error_of_the_docs_index_keeps_its_text` (`crates/clawg-core/src/memory/project_docs/mod.rs`).
- `a_sqlite_error_of_an_export_keeps_its_text` (`crates/clawg-core/src/memory/portability/export.rs`).

### SB7. Una sola traducción

Un `call` fallido sobre la conexión MUST traducirse con las conversiones de `crates/clawg-core/src/memory/store/error.rs`: los `From` de los errores de los tres crates y `failed_call` (`error.rs:65`). Una migración fallida se traduce con `failed_migration` (`error.rs:82`). Ningún archivo de `crates/clawg-core/src` MUST nombrar una variante de `tokio_rusqlite::Error` (`tokio_rusqlite::Error::`) en su código de producción, salvo `memory/store/error.rs`.

**Test:** `no_memory_code_translates_a_connection_error_by_hand` (`crates/clawg-cli/tests/conventions.rs`).

### SB9. La superficie de `memory` es la que usan los otros crates

- Cada módulo que muestra `crates/clawg-core/src/memory/mod.rs` MUST estar nombrado por otro crate, en una ruta `clawg_core::memory::<módulo>` o en un grupo `clawg_core::memory::{…}`. Los muestra con un `pub mod <módulo>;` (`portability`, `project_docs`) o con un `pub use <carpeta>::<módulo>;` de una carpeta que la raíz declara `pub(crate) mod` ([`specs/quality`](../quality/spec.md), ML5). Los demás MUST ser `pub(crate)`.
- Dentro de un módulo `pub`, un ítem MUST ser `pub` sólo si otro crate lo usa, o si está en la firma de algo que otro crate usa; las dos gemelas de plataforma que tienen una definición por sistema (`keep_one_malloc_arena`, `sync_dir`) siguen `pub` en ambas.
- Un ítem que sólo usan los tests de otro crate MUST compilarse sólo con `cfg(any(test, feature = "testing"))`.
- Un ítem que sólo usa `eval_api` MUST compilarse sólo con `cfg(feature = "eval")`, o con `cfg(any(test, feature = "eval"))` si también lo usan los tests del núcleo; `query_context` es uno de ellos, entero.
- Un ítem que sólo usan los tests del núcleo MUST compilarse sólo con `cfg(test)`.
- Ningún ítem MUST quedar sin uso: el compilador lo marca porque nada lo oculta tras un `pub`.

Los dos clippy de `[workspace.lints.clippy]` MUST pasar con `-D warnings`:

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo clippy -p clawg-cli -- -D warnings
```

El segundo es lo que construye el release, sin `testing` ni `eval`.

**Tests:** `every_public_memory_module_is_named_outside_core` y `no_source_allows_dead_code` (`crates/clawg-cli/tests/conventions.rs`). Además, los dos clippy.

## DT1. Leer un nombre desconocido no pierde la fila ni su texto

Leer `memory_type` o `status` MUST dar un `Stored<T>`: `Known(T)` para un nombre conocido y `Other(texto)` para cualquier otro, sin fallar. `as_str` MUST devolver el texto leído. Un valor que no es texto MUST fallar como falla el `String` (`InvalidColumnType`).

#### Escenario: un nombre desconocido
- GIVEN una columna con `observation`
- WHEN se lee como `StoredType`
- THEN es `Other("observation")`, `as_str()` es `"observation"` y `known()` es `None`

**Tests** (`crates/clawg-core/src/memory/domain/record.rs`): `a_stored_name_the_code_knows_reads_as_its_variant`, `a_stored_name_the_code_does_not_know_keeps_its_text`, `a_stored_value_round_trips_through_sqlite_unchanged` y `a_stored_value_that_is_not_text_is_a_type_error`.

## DT3. Lo que se escribe y se serializa no cambia

`Stored<T>` MUST escribirse en SQLite y serializarse en JSON como su texto, sea `Known` u `Other`; su `Debug` MUST ser el del texto, como el del `String`. Ningún cuerpo de respuesta, mensaje de error ni contrato del agente MUST cambiar.

#### Escenario
- GIVEN `Known(UserPreference)`, `Other("observation")` y `Other("archived")`
- WHEN se serializan en un objeto JSON
- THEN el objeto es `{"known":"user_preference","other":"observation","status":"archived"}`

**Tests:** `a_stored_value_serializes_as_its_bare_text` y `a_stored_value_compares_by_its_text` (`crates/clawg-core/src/memory/domain/record.rs`), la parte JSON de los dos tests de [DT2](../retrieval/spec.md#dt2-una-fila-de-nombre-desconocido-sigue-apareciendo-donde-hoy-aparece), y `crates/clawg-cli/tests/api.rs` y los dos contratos del agente, sin editar ni `CLAWG_BLESS`.

## DT4. Las decisiones se toman sobre el enum

Cada decisión sobre un tipo o un estado leído MUST hacerse con un `match` o una comparación con `MemoryType` o `MemoryStatus`, y un nombre desconocido MUST tomar el camino que tomaba el comodín de antes:

| Decisión | Con un nombre desconocido |
|---|---|
| Puerta de estado del ranking (`score::score`) | no rankea (0) |
| Tasa de decaimiento (`score::lambda_for`) | la de reserva |
| Tier (`compute_tier`, `retier`, la función de SQL `compute_tier`) | el que tiene |
| Marca de una preferencia (`provenance::preference_mark`) | ninguna |
| Tipo protegido (PATCH, movimiento, disputa, borrado de proyecto, import) | no protegido |
| Fila viva (`StoredStatus::is_live`: revival, import, translate) | no viva |
| Fuente de una conclusión (`SourceState::of`) | viva |

`MemoryStatus::is_live` MUST ser verdadero sólo para `Active` y `Disputed`, lo mismo que admite `status IN ('active', 'disputed')`.

#### Escenario: tier
- GIVEN `compute_tier(3, 5.0, 9, 'observation')` en SQL
- WHEN se evalúa
- THEN da 3

**Tests:** `every_status_has_its_stored_name` y `only_an_active_or_disputed_row_is_live` (`crates/clawg-core/src/memory/domain/record.rs`), `a_status_the_code_does_not_know_never_ranks` y `lambda_for_memory_dispatches_on_memory_type` (`crates/clawg-core/src/memory/retrieval/score.rs`), `the_tier_udf_keeps_the_tier_of_a_type_it_does_not_know` (`crates/clawg-core/src/memory/store/tier.rs`) y `source_state_cases` (`crates/clawg-core/src/memory/upkeep/synthesis.rs`), con un caso `archived`.

## DT6. Cada nombre que compara el SQL es conocido

Los literales de `status` y `memory_type` MUST seguir escritos en el texto del SQL. Cada literal que el código de producción o una migración compara con esas columnas (`=`, `<>`, `!=`, `IN (...)`) MUST ser un nombre conocido.

**Tests** (`crates/clawg-cli/tests/conventions.rs`): `compared_names_reads_the_literals_a_line_compares` y `every_status_and_type_the_sql_compares_is_one_the_code_knows`.
