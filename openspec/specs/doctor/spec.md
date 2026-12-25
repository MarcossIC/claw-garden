# doctor — Especificación

Fuente de verdad de `clawg doctor`: qué `clawg` resuelve el PATH y qué está mal en el directorio de datos, en el store y en el registro de Claude Code, con la evidencia y el siguiente paso seguro, sin escribir nada. Cómo `clawg setup claude-code` escribe ese registro está en [`specs/setup`](../setup/spec.md); el enmascarado y `clawg purge`, en [`specs/secrets`](../secrets/spec.md); los snapshots, en [`specs/storage`](../storage/spec.md); el registro de corridas del hook que muestra (HR6 y HR7), en [`specs/hooks`](../hooks/spec.md).

**Origen:**
- [doctor-checks](../../changes/archive/2026-10-20-doctor-checks/proposal.md), archivado el 2026-10-20. Los ids de requisito son los de esa spec. El análisis del PATH (`analyze`) es anterior y queda como estaba.
- [agent-authorship](../../changes/archive/2026-10-22-agent-authorship/proposal.md), archivado el 2026-10-22: `memory.topic` y `memory.content_hash` agrupan por proyecto y nombran a los autores; el texto de `fallback_agent`.
- [language-preference](../../changes/archive/2026-10-23-language-preference/proposal.md), archivado el 2026-10-23: los chequeos `preferences` y `protocol_block` (LP14).
- [cli-language](../../changes/archive/2026-10-23-cli-language/proposal.md), archivado el 2026-10-23: `message` en el idioma del comando (R1) y el resto del hallazgo igual en los dos idiomas (CL4).
- [project-registry](../../changes/archive/2026-10-25-project-registry/proposal.md), archivado el 2026-10-25: el chequeo `project_remotes` (R7, su RG5).
- [project-locators](../../changes/archive/2026-10-27-project-locators/proposal.md), archivado el 2026-10-27, su entrega 1, que sale en 0.65.0: los chequeos `projects` y `project_remotes` leen las carpetas de `project_path` (V27), con los mismos hallazgos. Un store anterior a V27 se lee con la tabla que tiene. Su entrega 2a, en la misma versión: los chequeos `project_duplicates`, `project_orphans` y `project_merges` (R7). Su entrega 2b: el chequeo `project_deletes`, y un proyecto borrado ni es un duplicado ni deja huérfanas a sus filas (R7). Su entrega 3b: el chequeo `project_subfolders` (R7).
- [native-memory-import](../../changes/archive/2026-10-31-native-memory-import/proposal.md), archivado el 2026-10-31, que sale en 0.72.0: el chequeo `native_memory` (NM7). Cómo se importa esa memoria está en [`specs/portability`](../portability/spec.md) (NM1 a NM6).
- [hook-run-log](../../changes/archive/2026-11-04-hook-run-log/proposal.md), archivado el 2026-11-04, sale en 0.76.0: el chequeo `hooks.runs` (HR6 y HR7). Lo que lee está en [`specs/hooks`](../hooks/spec.md) (HR1 a HR5 y HR8).
- [protocol-block](../../changes/archive/2026-11-17-protocol-block/proposal.md), archivado el 2026-11-17, que sale en 0.88.0: la frescura del bloque del protocolo (PB2) y el chequeo `protocol_block` con o sin preferencia (PB3), que reemplaza lo que LP14 decía de ese chequeo. El sello y las variantes están en [`specs/setup`](../setup/spec.md).
- [repeated-errors](../../changes/archive/2026-11-19-repeated-errors/proposal.md), archivado el 2026-11-19, que sale en 0.90.0: los hallazgos `tool_rules` y `tool_hooks` (RE8, al final de esta spec). Lo que aprende el libro está en [`specs/hooks`](../hooks/spec.md) (RE1 a RE6), y los hooks que faltan los instala [`specs/setup`](../setup/spec.md) (RE7).
- [daily-use-fixes](../../changes/archive/2026-11-29-daily-use-fixes/plan.md), archivado el 2026-11-29, sale en 0.97.0: el pedazo que dos saves comparten cuenta con el más nuevo en R6, y `hooks.runs` lee también `hook-events.jsonl` y cuenta cada evento en HR6.
- [contract-diet](../../changes/archive/2026-11-20-contract-diet/proposal.md), archivado el 2026-11-20, sale en 0.92.0: la frescura de un sello con una variante desconocida (CD4), que da `stale`. El bloque `lean` no cambia la clasificación: se compara con el texto de su variante como cualquier otro (PB2).

**Dónde vive:** las decisiones en `crates/clawg-cli/src/doctor/` (`finding.rs`, el sobre y el resumen; `checks.rs`, los chequeos puros; `mcp.rs`, el registro; `mod.rs`, el PATH y la lectura en `run`); los hechos del store en `crates/clawg-core/src/memory/projects/inspect.rs`; la lectura del registro del hook en `crates/clawg-cli/src/hook_log.rs`, y si el hook de Cursor o de Antigravity está instalado en `crates/clawg-cli/src/setup/cursor.rs` y `crates/clawg-cli/src/setup/antigravity.rs`. Un test citado como «(`doctor`)» está en el `mod tests` de alguno de esos archivos.
- [retire-legacy-kinds](../../changes/archive/2026-11-07-retire-legacy-kinds/proposal.md), archivado el 2026-11-07, que sale en 0.79.0 (RL8, al final de esta spec; `project_orphans` y `project_deletes` dejan de nombrar las tablas que V32 retira). Los requisitos de ese cambio se numeran R1 a R10 allí y RL1 a RL10 acá, para no chocar con los ids de cada spec.

## R1. Un sobre uniforme y el JSON de antes

`clawg doctor` MUST imprimir un objeto JSON que conserve `exe`, `version`, `profile`, `installs`, `winner`, `shadowed` y `duplicates` con los tipos de hoy, y sume `data_dir` (la ruta del perfil), `checks` y `summary`.

`checks` MUST ser una lista de hallazgos, cada uno con:

| Campo | Contenido |
|---|---|
| `check_id` | Estable, en inglés (`path`, `store.schema`, `memory.topic`, …) |
| `severity` | `ok`, `info`, `warn` o `error` |
| `reason_code` | Estable por causa (`shadowed`, `stale`, `dangling`, …); `healthy` para `ok` |
| `message` | Una frase para una persona, en el idioma del comando ([`specs/preferences`](../preferences/spec.md), CL1): en inglés sin preferencia |
| `evidence` | Un objeto con hechos medidos: rutas, conteos, ids, fechas, nombres de agente o de proyecto |
| `safe_next_step` | Un comando que se puede copiar, o `null` |
| `requires_confirmation` | `true` cuando ese paso cambia datos |

`summary` MUST contar los hallazgos por severidad (`ok`, `info`, `warn`, `error`). Cada chequeo que corre MUST aportar al menos un hallazgo: `ok` cuando no encontró nada, uno por causa en otro caso. Un chequeo que no aplica (el store no existe, el esquema no se puede leer) no aporta ninguno.

Ni `evidence` ni `message` ni `safe_next_step` MUST contener el texto de una fila de `memory`, una razón de veredicto, un `topic_key` o el contenido de una fila del outbox: sólo ids, tipos, conteos, rutas y nombres.

#### Escenario: compatibilidad
- GIVEN un PATH con dos copias de `clawg`
- WHEN se serializa el informe
- THEN tiene las claves de hoy con los mismos valores y además `checks` y `summary`

#### Escenario: sin contenido
- GIVEN un store con una fila que contiene un secreto y viola una invariante
- WHEN corre `clawg doctor`
- THEN el hallazgo nombra su id y la salida no contiene el secreto

**Tests:** `the_report_serialises_the_documented_fields`, `a_finding_serialises_its_envelope`, `the_summary_counts_findings_by_severity` (`doctor`, mod tests); `doctor_prints_no_row_content` (`crates/clawg-cli/tests/binary.rs`).

## R2. Código de salida

`clawg doctor` MUST salir 1 cuando algún hallazgo es `error` y 0 en otro caso. Un PATH donde el primer `clawg` no es el binario que corre, o con una segunda copia, MUST dar un hallazgo `error`, así que sale 1 como hoy.

#### Escenario: un aviso no falla
- GIVEN un store sin ningún snapshot
- WHEN corre `clawg doctor`
- THEN hay un hallazgo `backup.age` `warn` y sale 0

**Tests:** `the_exit_code_fails_only_on_an_error`, `path_findings` (`doctor`); `doctor_reads_a_running_daemons_store_without_changing_it` y `doctor_prints_no_row_content`, que salen 0 con avisos (`binary.rs`).

## R3. Se lee el store sin lock y sin escribir

`clawg doctor` MUST leer `memory.db` sin tomar el lock del store y sin escribir (sólo `store.owner` lo prueba un instante, cuando `memory.owner` nombra un titular, como hace `clawg status`): ni el archivo ni su WAL MUST cambiar de contenido, con el daemon vivo o parado, y sin `-wal` ni `-shm` nuevos junto a un store parado. Sin `memory.db` MUST dar `store.schema` `info` `missing` y no correr los chequeos que leen filas.

El esquema se compara con el del binario como en `clawg status`:

| Estado | Severidad | `reason_code` | Siguiente paso |
|---|---|---|---|
| al día | `ok` | `healthy` | — |
| sin migraciones aplicadas | `info` | `fresh` | — |
| migraciones pendientes | `info` | `pending` | `clawg serve --profile P` (el arranque escribe un snapshot `pre-migration` y migra) |
| de un clawg más nuevo | `error` | `newer` | — |
| divergente | `error` | `diverged` | — |
| ilegible | `error` | `unreadable` | — |

Un store más nuevo, divergente, ilegible o sin migraciones MUST NOT leerse más allá de su historia. Uno con migraciones pendientes MUST leerse con las tablas y columnas que tiene: un chequeo cuya tabla o columna falta no aporta hallazgos.

`store.owner` MUST decir quién tiene el store: `ok` sin titular, `info` `held` con el titular (`daemon`, `maintenance`, `eval`) y su pid, confirmado con el try-lock de `StoreLock::current_owner`.

#### Escenario: daemon vivo
- GIVEN un daemon que tiene el store y escribe con WAL
- WHEN corre `clawg doctor`
- THEN los hallazgos se leen y `memory.db`, `memory.db-wal` no cambian

#### Escenario: versión anterior
- GIVEN un store migrado hasta V10 con filas
- WHEN se inspecciona
- THEN `store.schema` es `pending`, los chequeos que necesitan V11 o posteriores no aportan nada y el archivo no cambia

**Tests:** `inspecting_leaves_the_store_unchanged`, `a_store_at_an_older_schema_is_read_with_what_it_has`, `a_newer_store_is_not_read_past_its_history`, `a_missing_store_has_no_facts` (`crates/clawg-core/src/memory/projects/inspect.rs`); `schema_findings_follow_the_plan`, `owner_findings` (`doctor`); `doctor_reads_a_running_daemons_store_without_changing_it` (`binary.rs`).

## R4. Contrato de embedding sin cargar el modelo

`store.contract` MUST comparar la fila de `embedding_contract` con el contrato que `clawg serve` verificaría (`bootstrap::serving_contract`), sin cargar el modelo: el del embedder de producción (`E5_MODEL_ID`, dimensión 384 y sus dos prefijos), o en un build `testing` el del modelo falso cuando `CLAWG_TEST_EMBEDDER` lo nombra, como el daemon de ese build:

| Estado | Severidad | `reason_code` |
|---|---|---|
| igual | `ok` | `healthy` |
| sin fila (el modelo nunca cargó) | `info` | `not_recorded` |
| la misma red con pooling CLS (`is_pooling_upgrade`) | `info` | `pooling_upgrade`; el arranque re-embebe con un snapshot `pre-reembed` |
| cualquier otra diferencia | `error` | `mismatch`; la evidencia nombra lo guardado y lo esperado |

**Tests:** `contract_findings` (`doctor`); `the_expected_contract_is_what_the_embedder_records` (`embedder.rs`); el contrato `ok` del modelo falso en `doctor_reads_a_running_daemons_store_without_changing_it` (`binary.rs`).

## R5. Archivos del directorio de datos

| `check_id` | Hallazgo | Severidad | Siguiente paso |
|---|---|---|---|
| `data_dir` | el directorio no existe | `info` `missing` | — |
| `data_dir` | (Unix) tiene bits de grupo u otros | `warn` `open_mode`, con el modo | `chmod 700 <dir>` |
| `socket` | la ruta de `clawg.sock` no entra en `sun_path` (o, en Windows, no es Unicode) | `error` `path_unusable`, con la ruta, el largo y el tope | — |
| `backup.age` | un store con filas sin ningún snapshot en `<data>/backups` | `warn` `none` | `clawg backup --profile P` |
| `backup.age` | el snapshot más nuevo tiene más de 30 días según su nombre | `warn` `stale`, con el nombre y los días | `clawg backup --profile P` |
| `spill` | `ingest-pending.jsonl` presente | `info` `pending` (el próximo arranque lo pasa al outbox) | — |
| `spill` | `ingest-pending.rejected.jsonl` presente | `warn` `rejected`, con la ruta y la cantidad de líneas | — |
| `sharing` | `sharing.json` ilegible | `warn` `invalid`, con el error (no se comparte nada) | `clawg sharing --profile P` |

La edad de un snapshot MUST salir de su nombre (`parse_snapshot_time`, pura), no del reloj del sistema de archivos. Un nombre que no es de un snapshot no cuenta.

**Tests:** `data_dir_findings`, `socket_findings`, `backup_findings`, `spill_findings`, `sharing_findings` (`doctor`); `snapshot_times_come_from_their_names` (`backup.rs`).

## LP14. La preferencia y el bloque del protocolo

Cuando `preferences.json` existe, `doctor` MUST sumar el chequeo `preferences` (`checks::preferences`, `crates/clawg-cli/src/doctor/checks.rs:322`): `ok` legible, o `warn` `invalid` con la causa en `message`, sin `safe_next_step` y con el path en `evidence`. Sin el archivo MUST NOT sumarlo. El chequeo `protocol_block` (`checks.rs:350`), sobre el `CLAUDE.md` del usuario que lee `setup`, es de PB3: lo suma con o sin preferencia, siempre que el archivo tenga un bloque, y clasifica el bloque como dice PB2.

**Test:** `preferences_findings` y `protocol_block_findings` (`doctor/checks.rs`); `doctor_names_a_broken_preferences_file` (`tests/binary.rs`).

## PB2. La frescura del bloque

Una función pura MUST clasificar un bloque instalado, dado el idioma preferido y la versión propia, contra el bloque que este binario escribiría para la variante que dice el sello (o la de por defecto, sin variante elegida):

- `current`, si los cuerpos son iguales;
- `newer`, si difieren y el sello tiene una versión posterior a la propia;
- `stale`, si difieren en cualquier otro caso, también sin sello o con un sello que no se lee.

La clasificación MUST NOT mirar la versión cuando los cuerpos son iguales, de modo que un bloque que escribió una versión anterior con el mismo texto es `current`.

Bloque, sello, variante, cuerpo y versión propia son los de [`specs/setup`](../setup/spec.md), PB1. La función es `setup::freshness`.

#### Escenario: mismo texto, otra versión
- GIVEN un bloque `full` con sello `0.87.0` cuyo cuerpo es el que escribe `0.88.0`
- WHEN se clasifica con la versión propia `0.88.0`
- THEN es `current`

#### Escenario: el bloque de antes de verdict-on-replace
- GIVEN un bloque sin sello con el texto que pide juzgar cada cercana como `compatible` o `scoped`
- WHEN se clasifica con la versión propia `0.88.0`, sin preferencia
- THEN es `stale`

#### Escenario: un bloque de un binario posterior
- GIVEN un bloque con sello `0.90.0` y otro cuerpo
- WHEN se clasifica con la versión propia `0.88.0`
- THEN es `newer`

#### Escenario: una variante que este binario no conoce
- GIVEN un bloque con el sello `<!-- clawg 0.99.0 protocol=leaner -->` y la versión propia `0.88.0`
- WHEN se clasifica
- THEN es `stale`, no `newer`, porque el sello se lee como ilegible (CD4 de [`specs/setup`](../setup/spec.md))

**Tests:** `a_block_is_current_stale_or_newer` y `a_stamp_with_an_unknown_variant_reads_as_stale` (`setup.rs`).

## PB3. `doctor` revisa el bloque con preferencia o sin ella

`doctor` MUST sumar el chequeo `protocol_block` siempre que el `CLAUDE.md` del usuario tenga un bloque, haya preferencia de idioma o no, con la clasificación de PB2:

- `current`: `ok` `healthy`;
- `stale`: `warn` `stale`, con `safe_next_step` `clawg setup claude-code --profile P` y un `message` que dice que el bloque no es el que escribe este clawg y que el agente puede leer ahí otras reglas que en las instrucciones del servidor, sin nombrar el idioma preferido cuando no lo hay;
- `newer`: `info` `newer`, sin `safe_next_step`, con un `message` que dice que lo escribió un clawg posterior;
- un archivo que no se lee o un marcador suelto: `warn` `unreadable`.

`evidence` MUST llevar `path`, `written_by` (la versión del sello, o `null`) y `this_version` (la versión propia). Sin bloque, `doctor` MUST sumar `info` `not_installed` sólo con preferencia, y sin preferencia MUST NOT sumar ningún hallazgo `protocol_block`. Cada `message` MUST estar en los dos idiomas (CL4).

`preferences` sigue siendo de LP14, sólo con el archivo; `protocol_block` ya no espera a una preferencia.

#### Escenario: sin preferencia, un bloque viejo
- GIVEN un perfil sin `preferences.json` y un `CLAUDE.md` con un bloque sin sello y otro texto
- WHEN corre `clawg doctor --profile dev`
- THEN hay un hallazgo `protocol_block` `warn` `stale` con `safe_next_step` `clawg setup claude-code --profile dev`
- AND su `evidence.written_by` es `null`

#### Escenario: sin preferencia, sin bloque
- GIVEN un perfil sin `preferences.json` y un `CLAUDE.md` sin marcadores
- WHEN corre `clawg doctor`
- THEN no hay hallazgos `protocol_block`

#### Escenario: después de `setup`
- GIVEN el `CLAUDE.md` que deja `clawg setup claude-code --profile dev`, con cualquier variante
- WHEN corre `clawg doctor --profile dev`
- THEN `protocol_block` es `ok` `healthy`

**Tests:** `protocol_block_findings` (`doctor/checks.rs`), con `newer` y con el mensaje sin preferencia; `the_findings_are_the_same_in_both_languages_but_their_message` (`checks.rs`), con los hallazgos nuevos; `doctor_marks_an_old_block_stale_without_a_preference` (`tests/binary.rs`). `doctor_names_a_broken_preferences_file` (`tests/binary.rs`) sigue igual: su sandbox no tiene bloque.

## CL4. Sólo `message` cambia de idioma

Cada chequeo de `checks.rs` y `mcp.rs` MUST recibir el idioma del comando, que `doctor::run` lee de `preferences.json`, y componer su `message` con un `match` sobre `Lang`. Los hallazgos de unos mismos hechos MUST tener, en `en` y en `es`, el mismo `check_id`, `severity`, `reason_code`, `evidence`, `safe_next_step` y `requires_confirmation`; sólo `message` cambia. Una causa que va en `evidence` (la de `config_unreadable`, por ejemplo) MUST quedar en inglés. Las claves y los demás valores del JSON de `doctor`, y su código de salida, MUST NOT cambiar.

#### Escenario: mismos hechos, dos idiomas
- GIVEN los hechos que hacen saltar cada `reason_code` de `checks.rs` y `mcp.rs`
- WHEN se corren los chequeos con `en` y con `es`
- THEN las dos listas de hallazgos son iguales salvo en `message`, y cada `message` de `es` es distinto del de `en`

**Test:** `the_findings_are_the_same_in_both_languages_but_their_message` y `a_finding_in_spanish_agrees_with_its_number` (`doctor/checks.rs`), `the_mcp_findings_are_the_same_in_both_languages_but_their_message` (`doctor/mcp.rs`); `doctor_speaks_the_preferred_language` (`tests/binary.rs`).

## R6. Invariantes del estado de `memory`

Una fila está viva cuando `deleted_at IS NULL AND status <> 'superseded'`. Un save es el conjunto de filas de un mismo `save_id` de `memory_piece`, o la fila sola cuando no tiene vínculo. Una revisión conserva las filas de los pedazos que no cambió, así que una fila puede estar en dos saves: para el invariante 1 MUST contar con el save más nuevo que la tiene y cuyo primer pedazo está vivo (`topic_versions`, `crates/clawg-core/src/memory/projects/inspect.rs`; test `a_piece_a_newer_save_reuses_counts_with_the_newer`). Cada invariante MUST ser una consulta de sólo lectura, y cada violación MUST nombrar ids:

| # | `check_id` | Violación | Severidad | `reason_code` |
|---|---|---|---|---|
| 1 | `memory.topic` | más de un save vivo por (proyecto, `topic_key`), de cualquier autor | `warn` | `several_live_saves`, con los autores (`agents`, `null` por una fila sin autor), el proyecto y la primera fila de cada save |
| 2 | `memory.superseded_by` | una fila no borrada `superseded` cuyo `superseded_by` es nulo o no existe | `warn` (`dangling`) si su causa es `revision` o nula; `info` (`dangling_verdict`) si es `verdict`, que `purge` deja a propósito | |
| 3 | `memory.revived_from` | `revived_from` que no existe | `info` | `dangling` (sólo impide volver a ocultarla al restaurar una fila purgada) |
| 4 | `memory.content_hash` | dos filas vivas con el mismo `content_hash` en el mismo proyecto, de cualquier autor | `warn` | `live_duplicates`, con los autores (`agents`), el proyecto y los ids |
| 5 | `memory.pieces` | un save cuyo primer pedazo ya no existe y algún otro vínculo guarda `context` | `warn` | `purged_header`, con el `save_id`: el texto purgado sigue en `memory.db` |
| 6 | `memory.disputed` | una fila viva `disputed` sin ninguna fila viva en `disputed_against` | `info` | `no_live_rival` (la limpieza diaria la devuelve a `active`) |

Un vínculo de `memory_piece` hacia una fila que no existe sin `context` no es una violación: `purge` lo deja a propósito para decir qué pedazo falta.

Las reglas 1 y 4 agrupan por proyecto, como la clave de tema y el dedup ([`specs/ingest`](../ingest/spec.md)). Una base de una versión anterior, cuando esas reglas eran por agente y proyecto, puede tener dos agentes con un titular o un mismo texto vivo cada uno en un proyecto: el doctor los marca, sin `safe_next_step`, y el próximo save con esa clave reemplaza a los dos. Dos agentes que `sharing.json` oculta entre sí también pueden dejar un titular cada uno a propósito, y el doctor, que no lee la política, los marca igual.

#### Escenario: pedazos de un save
- GIVEN un save largo de tres pedazos vivos bajo un mismo `topic_key`
- WHEN se inspecciona
- THEN `memory.topic` no da violación

#### Escenario: cada invariante
- GIVEN una base que viola una sola de las seis
- WHEN se inspecciona
- THEN aparece sólo esa violación, con sus ids; la base sana no da ninguna

**Tests:** `a_healthy_store_breaks_no_invariant`, `two_live_saves_of_one_topic_are_found`, `the_pieces_of_one_save_are_one_version`, `a_superseded_row_whose_winner_is_gone_is_found`, `a_dangling_revived_from_is_found`, `live_rows_with_one_hash_are_found`, `a_purged_header_left_in_the_links_is_found`, `a_dispute_without_a_live_rival_is_found` (`inspect.rs`); `invariant_findings` (`doctor`).

## R7. Outbox, agentes y proyectos

| `check_id` | Hallazgo | Severidad | Siguiente paso |
|---|---|---|---|
| `outbox` | filas `pending` sin daemon | `info` `pending`, con la cantidad | `clawg serve --profile P` |
| `outbox` | una fila `failed` | `warn` `failed`, una por fila, con el `operation_id`, el agente y los intentos | `clawg outbox retry <OPERATION_ID> --agent <AGENT> --profile P` |
| `agents` | siempre que haya filas | `ok`, con cada agente y sus filas vivas y totales | — |
| `agents` | filas vivas del agente de respaldo `mcp` | `warn` `fallback_agent`, con la cantidad: un cliente no dio `--agent` ni `clientInfo.name`; todo agente las lee y las cambia, pero el workspace y RECENT del agente real del cliente no las incluyen | — |
| `projects` | una carpeta de `project_path` cuyo id no es ninguno de los que su raíz puede recibir (`candidate_id(root_path, 0..64)`, `is_candidate_for`) | `warn` `id_mismatch`, con el id y la ruta | — |
| `project_remotes` | un proyecto con dos o más remotos atados en `project_remote`: lo que deja un repositorio clonado en el camino de otro con un clawg anterior a 0.63.0, o un remoto renombrado | `warn` `several_remotes`, con el id, sus remotos y cada raíz que lo usa (las carpetas con ese id y las raíces cuya clave actual, leída con `origin_key`, es uno de ellos) con su clave actual | — |
| `project_remotes` | ninguno | `ok`, con cuántos remotos hay | — |
| `project_duplicates` | dos proyectos vivos con el mismo nombre, sin distinguir mayúsculas | `warn` `same_name`, con los dos ids y sus nombres | `clawg projects merge <el más nuevo> --into <el más viejo> --dry-run --profile P` |
| `project_duplicates` | carpetas de dos proyectos vivos con el mismo primer commit que ningún par de remotos distingue (alguna sin remoto, o el mismo) | `warn` `same_first_commit`, con los dos ids, sus nombres y el commit | el mismo |
| `project_duplicates` | ninguno, o sólo pares con una sugerencia respondida (`apart`, `merged`) o con un proyecto borrado (que no es un duplicado, ni por el nombre ni por el primer commit, ni por una lápida que lleva a él) | `ok`, con cuántos proyectos vivos hay | — |
| `project_orphans` | un id con filas en `memory`, borradas incluidas, que `project` no tiene | `warn` `no_project`, con el id y sus filas | — |
| `project_orphans` | ninguno | `ok`, con cuántos ids tienen filas | — |
| `project_merges` | filas bajo una lápida | `warn` `rows_under_merged`, con el id, su proyecto vivo y las filas de cada tabla | `clawg projects merge <la lápida> --into <su proyecto vivo> --dry-run --profile P` |
| `project_merges` | una lápida cuya cadena no termina en un proyecto vivo: un ciclo, más de `MAX_MERGE_HOPS` uniones o un id que `project` no tiene | `warn` `broken_merge`, con el id y su `merged_into` | — |
| `project_merges` | ninguno | `ok`, con cuántas lápidas hay | — |
| `project_deletes` | un proyecto borrado (`project.deleted_at`) con filas vivas en `memory`: sólo puede pasar en un store editado a mano (una memoria viva lo hace volver al usarse) | `warn` `live_under_deleted`, con el id, su borrado abierto más reciente (o null) y las filas vivas | — |
| `project_deletes` | ninguno | `ok`, con cuántos proyectos borrados hay | — |
| `project_subfolders` | una subcarpeta declarada (`project_subfolder`, V30) cuyo repositorio o destino no está en `project`: sólo en un store editado a mano. Una lápida o un proyecto borrado en un lado no es un hallazgo | `warn` `broken_subfolder`, con el repositorio, el subcamino y el destino | — |
| `project_subfolders` | ninguna | `ok`, con cuántas declaraciones hay | — |

Los tres chequeos de proyectos anteriores a `project_deletes` corren desde V27, cuando `project` es la tabla de los proyectos (`StoreFacts::registry`); en un store anterior no aportan nada. `project_deletes` corre desde V29, cuando existe `project_delete` (`StoreFacts::open_deletes` es `None` antes): sin ella no hay hallazgo, ni un `ok`. `project_subfolders` corre desde V30, cuando existe `project_subfolder` (`StoreFacts::subfolders` es `None` antes). Un proyecto borrado es un proyecto para `project_orphans` y `project_merges`: sus filas no son huérfanas y una cadena de lápidas que termina en él no está rota. Ningún paso pide confirmación: una unión en seco no escribe nada. La cadena de una lápida se sigue como la sigue `canonical` ([`specs/project`](../project/spec.md), PL12).

Con filas `pending` y un daemon vivo no hay hallazgo: las está ingiriendo.

**Tests:** `the_facts_name_agents_projects_the_outbox_and_the_contract`, `the_facts_name_the_remotes_of_each_project`, `the_facts_name_the_projects_their_folders_answers_and_rows` (`inspect.rs`); `outbox_findings`, `agent_findings`, `project_findings`, `a_project_id_assigned_to_its_root_is_ok`, `project_remote_findings`, `shell_words_are_quoted_only_when_a_shell_would_read_them`, `the_duplicates_are_named_by_name_and_by_first_commit`, `a_pair_kept_apart_is_no_duplicate`, `an_id_without_a_project_is_named`, `rows_under_a_merged_project_and_a_broken_chain_are_named`, `a_deleted_project_is_no_duplicate_nor_orphan` y `live_rows_under_a_deleted_project_are_named` (`doctor`); `the_facts_read_a_deleted_project_where_the_schema_has_one` y `a_deleted_project_is_no_duplicate_and_leads_nowhere_for_a_tombstone` (`inspect.rs`).

## R8. El registro MCP de Claude Code

`mcp` MUST leer, sin escribirlo, el `.claude.json` que lee `clawg setup claude-code` (`$CLAUDE_CONFIG_DIR/.claude.json` o `~/.claude.json`) y buscar el servidor del perfil (`clawg`, `clawg-dev`) en `mcpServers`:

| Estado | Severidad | `reason_code` | Siguiente paso |
|---|---|---|---|
| registrado con este binario y `--agent` | `ok` | `healthy` | — |
| sin archivo o sin el servidor | `info` | `not_registered` | `clawg setup claude-code --profile P` |
| archivo ilegible o JSON inválido | `warn` | `config_unreadable` | — |
| `command` absoluto que no existe | `error` | `binary_missing` | `clawg setup claude-code --profile P` |
| `command` absoluto que existe y no es este binario | `warn` | `other_binary` | — |
| `args` sin `--agent` | `warn` | `no_agent` | `clawg setup claude-code --profile P` |

La decisión MUST ser una función pura del texto del archivo, el perfil, el binario que corre y un predicado `exists`.

**Tests:** `mcp_findings` (`doctor`).

## NM7. La memoria propia de Claude Code

`native_memory` MUST listar los archivos de tema (NM1 de [`specs/portability`](../portability/spec.md)) de cada `memory/` bajo `<dir de Claude Code>/projects` (el dir es `$CLAUDE_CONFIG_DIR` o `~/.claude`) sin leer su texto, y compararlos por origen (`claude-code:<proyecto>/<archivo>`) con los `created_by_ref` de las filas `source = 'import'`, borradas o no (`StoreFacts::claude_code_imports`). Sólo cuando el `.claude.json` de R8 registra el servidor del perfil (`mcp::registered`):

| Estado | Severidad | `reason_code` | Siguiente paso |
|---|---|---|---|
| algún archivo sin importar | `info` | `not_imported`, con `dir`, `projects`, `files` y `not_imported` | `clawg import --from claude-code <dir> --dry-run --profile P` |
| todos importados | `ok` | `healthy`, con lo mismo | — |

Sin el servidor registrado o sin archivos de tema MUST NOT haber hallazgo. Un archivo reescrito después de importarlo no se nombra (su origen ya está); un segundo import lo trae como versión nueva. La decisión MUST ser una función pura del directorio, los archivos, los orígenes importados, el registro y el perfil.

**Tests:** `native_memory_is_named_until_every_file_is_imported`, `a_server_is_registered_when_the_config_names_it` (`doctor`); `the_facts_name_the_origins_imported_from_claude_code` (`inspect.rs`); `doctor_names_native_memory_not_imported` (`crates/clawg-cli/tests/binary.rs`).

## HR6. `clawg doctor` muestra las últimas corridas

La corrida, el registro y `outcome` se definen en [`specs/hooks`](../hooks/spec.md).

`clawg doctor` MUST sumar un hallazgo `hooks.runs` de severidad `info` cuando el registro tiene corridas de `session-start` (`reason_code` `recent`; sin ninguna, `not_run` como hasta ahora), con un `message` en el idioma del comando que lista las últimas 5 de esas, la más nueva primero: su antigüedad, el cliente, la última parte de `folder` (o `(N carpetas)` con varias, o `(sin carpeta)`) y qué pasó, en palabras. `evidence` MUST traer las últimas 20 completas, la más nueva primero, en `total` cuántas corridas de `session-start` hay y en `by_event` cuántas líneas hay de cada evento y de cada `outcome` dentro de él, de todo el registro (test `the_hook_runs_count_each_event_and_list_only_the_starts`). Lee `hook-runs.jsonl`, `hook-events.jsonl` y, si hace falta, sus `.1`, ignora las líneas que no son una corrida, MUST NOT abrir el store para esto y MUST NOT cambiar el código de salida ni la severidad por ningún `outcome`. El JSON de `clawg doctor` es la salida completa, y es lo que se pega. Una línea dañada (un byte que no es UTF-8, una línea cortada) MUST costar sólo esa línea, y un `at_ms` extremo MUST NOT hacer fallar el cálculo de la antigüedad. Para `bad_input`, el mensaje MUST decir que la entrada no se pudo leer, no que no era JSON.

#### Escenario: corridas de dos clientes
- GIVEN siete corridas en el registro
- WHEN corre `clawg doctor`
- THEN `hooks.runs` es `info`, su `message` lista las cinco últimas y su `evidence.runs` las siete

**Tests:** `a_damaged_file_costs_only_its_damaged_lines` (`hook_log.rs`), `a_run_stamped_at_the_extremes_does_not_panic`, `bad_input_does_not_claim_the_input_was_not_json` (`checks.rs`), `recent_runs_are_listed_newest_first_five_in_the_message_and_twenty_in_the_evidence`, `every_outcome_has_words_and_none_raises_the_severity`, `a_folder_is_named_by_its_last_part`, `ages_are_counted_in_words` (`checks.rs`), `doctor_lists_the_hook_runs_and_still_exits_0` (`tests/binary.rs`).

## HR7. El hook instalado sin corridas registradas

Con el hook de Cursor (`~/.cursor/hooks.json`) o el hook `SessionStart` de Antigravity (`~/.gemini/config/hooks.json`) del perfil instalado y sin corridas, `clawg doctor` MUST dar un hallazgo `hooks.runs` `info` con `reason_code` `not_run`, que nombra al cliente instalado (o ambos), dice que el hook está instalado y todavía no hay corridas registradas, y que el paso siguiente es abrir un chat o sesión nueva y correr `clawg doctor` otra vez. MUST decir que una línea que falta no dice si el hook corrió, y MUST NOT decir que el cliente no lo corre: una escritura que falla o se pasa del plazo no deja línea ([`specs/hooks`](../hooks/spec.md), HR4). `evidence` lleva `cursor_hook_installed` y `antigravity_hook_installed`. Sin ninguno instalado y sin corridas MUST NOT dar ningún hallazgo `hooks.runs`.

#### Escenario: instalado y sin corridas
- GIVEN `clawg setup cursor` o `clawg setup antigravity` aplicado y ningún registro
- WHEN corre `clawg doctor`
- THEN `hooks.runs` es `info` `not_run`; y sin ninguno instalado no hay ningún `hooks.runs`

**Tests:** `an_installed_hook_with_no_runs_says_so_and_none_installed_says_nothing`, `an_installed_antigravity_hook_with_no_runs_is_reported` (`checks.rs`), `the_session_start_hook_of_this_profile_is_found_in_hooks_json` (`setup/cursor.rs`, `setup/antigravity.rs`), `doctor_says_when_the_installed_hook_has_no_runs`, `doctor_checks_antigravity_hook_and_protocol_block` (`tests/binary.rs`).

## AG7. El bloque del protocolo de Antigravity en `GEMINI.md`

`clawg doctor` MUST emitir `antigravity.protocol_block` con las mismas severidades, `reason_code` y `evidence` de PB2 y PB3 (y `safe_next_step` `clawg setup antigravity --profile P` para `stale` y `not_installed`) sobre `~/.gemini/config/GEMINI.md` cuando el archivo tiene un bloque, un marcador suelto o es ilegible, o cuando el hook `SessionStart` de Antigravity está instalado y hay preferencia de idioma sin bloque. Sin bloque ni hook de Antigravity instalado MUST NOT emitir ningún hallazgo `antigravity.protocol_block`.

**Tests:** `antigravity_protocol_block_findings`, `the_findings_are_the_same_in_both_languages_but_their_message` (`doctor/checks.rs`), `doctor_checks_antigravity_hook_and_protocol_block` (`tests/binary.rs`).

## RL8. Un store migrado no da hallazgos del almacén

Sobre una base recién migrada desde V31 con filas viejas, las invariantes de `inspect` MUST estar vacías, y `clawg doctor` MUST NOT dar ningún hallazgo `error` ni `warn` del almacén ([`specs/storage`](../storage/spec.md), RL1).

**Test:** `a_store_moved_from_trajectories_and_skills_breaks_no_invariant` (`crates/clawg-core/src/memory/store/migrations.rs`); `doctor_passes_over_a_store_whose_trajectories_and_skills_moved` (`crates/clawg-cli/tests/binary.rs`).

## RE8. `clawg doctor` muestra lo que aprendió y los hooks que faltan

`clawg doctor` MUST sumar un hallazgo `tool_rules` de severidad `info`, `reason_code` `learned`, cuando el libro de programas ausentes da alguna regla ([`specs/hooks`](../hooks/spec.md), RE5). Lo calcula con el PATH del proceso de `doctor`. Sus requisitos:

- Su `message`, en el idioma del comando, lista cada programa con sus sesiones y la antigüedad de su último fallo, y dice que borrar `tool-failures.jsonl` y `tool-failures.1.jsonl` del directorio de datos olvida todo.
- Cuando el `CLAUDE.md` del usuario, o el `CLAUDE.md` o el `.claude/CLAUDE.md` de la carpeta actual, nombra un programa como palabra entera (mayúsculas exactas, sin letras, cifras, `_` ni `-` pegadas), el `message` MUST decir qué archivo lo pide y que conviene instalarlo o sacarlo de ahí. Esos archivos sólo se leen cuando hay reglas.
- `evidence` trae `rules`, una lista con un objeto por regla: `program`, `tool`, `sessions`, `last_failure_ms` y `named_in` (las rutas que la nombran).
- `safe_next_step` es nulo.

Sin reglas, MUST NOT haber hallazgo `tool_rules`.

Cuando el `settings.json` del usuario, o el `.claude/settings.local.json` de la carpeta actual, tiene el hook de `session-start` de este perfil y le faltan el de `PostToolUse` o el de `PostToolUseFailure` en un grupo que corre después de una llamada a Bash (sin matcher, con uno vacío o `*`, o con `Bash` entre sus alternativas, que en una lista de nombres se separan por `|` o `,` con espacios opcionales, como `Edit| Bash`; uno bajo otro matcher cuenta como faltante, como en R3 de [`specs/setup`](../setup/spec.md)), MUST sumar un hallazgo `tool_hooks` de severidad `info`, `reason_code` `not_installed`, con `clawg setup claude-code` (o con `--local`, para el archivo de la carpeta) como `safe_next_step`. Sin el hook de `session-start`, no hay hallazgo, porque ese perfil no corre clawg.

Cuando uno de esos archivos tiene el hook de `session-start` de este perfil y le falta el de `Stop`, MUST sumar un hallazgo `stop_hook` de severidad `info`, `reason_code` `not_installed`, con el mismo `safe_next_step` que `tool_hooks` y `evidence` con `path` (`stop_hook`, `crates/clawg-cli/src/doctor/checks.rs`; `missing_stop_hook`, `crates/clawg-cli/src/setup.rs`): sin ese hook clawg no pide el resumen de la sesión ([`specs/hooks`](../hooks/spec.md), SS1). `tool_hooks` no nombra `Stop`. **Tests:** `a_settings_without_the_stop_hook_is_named`.

Cuando el `settings.json` de usuario tiene el hook de `session-start` de este perfil, MUST sumar un hallazgo `usage_telemetry` de severidad `info` si la telemetría de uso de Claude Code no puede llegar al daemon ([`specs/setup`](../setup/spec.md), TU1; `usage_telemetry`, `crates/clawg-cli/src/doctor/checks.rs`): `not_installed`, con `safe_next_step` `clawg setup claude-code --profile P` y `evidence` con `path`, cuando no tiene `OTEL_EXPORTER_OTLP_LOGS_ENDPOINT` y no se eligió `--telemetry off`; `other_port`, sin paso y con `path`, `endpoint` y `daemon_port`, cuando apunta al puerto del perfil y el daemon que corre está en otro o sin TCP. Con el daemon parado, con el endpoint del otro perfil o uno ajeno, o en el archivo de una carpeta, no da ninguno. No cambia el código de salida. **Tests:** `the_usage_telemetry_is_named_when_it_cannot_arrive`.

Ninguno de los dos hallazgos cambia el código de salida, y `doctor` MUST NOT escribir el libro.

#### Escenario: el `CLAUDE.md` que pide `eza`
- GIVEN un libro con la regla `eza` y un `CLAUDE.md` del usuario que dice «usar `eza` en lugar de `ls`»
- WHEN corre `clawg doctor`
- THEN hay un hallazgo `tool_rules` cuyo `named_in` es la ruta de ese `CLAUDE.md`, y el código de salida no cambia

**Tests:** `the_learned_rules_are_listed_with_the_files_that_ask_for_them`, `no_rules_no_finding`, `a_session_start_hook_without_the_tool_hooks_is_reported` (`crates/clawg-cli/src/doctor/checks.rs`); `doctor_names_what_the_ledger_learned_and_the_hooks_that_are_missing` y `doctor_has_nothing_to_say_without_rules_or_an_install` (`crates/clawg-cli/tests/binary.rs`).
