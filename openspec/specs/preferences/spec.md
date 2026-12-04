# preferences — Especificación

Fuente de verdad del comportamiento actual de las preferencias del usuario: el archivo `preferences.json` de un perfil, cómo se lee y se escribe, qué pasa sin él o con uno roto, y `clawg preferences`. La única preferencia es el idioma, `es` o `en`. Lo que el idioma cambia vive en las specs de cada parte: el idioma de cada fila en [`specs/storage`](../storage/spec.md) (LP4, LP5) y [`specs/portability`](../portability/spec.md) (LP6), el conteo del otro idioma en [`specs/retrieval`](../retrieval/spec.md) (LP7), el puente en [`specs/mcp`](../mcp/spec.md) (LP8 a LP11), `session-start` en [`specs/hooks`](../hooks/spec.md) (LP12), `setup` en [`specs/setup`](../setup/spec.md) (LP13), `doctor` en [`specs/doctor`](../doctor/spec.md) (LP14, CL4) y `rag-eval --lang-detect` en [`specs/eval`](../eval/spec.md) (LP15). Lo que el agente lee en el idioma preferido también: el protocolo, las descripciones de las herramientas y las respuestas del puente en [`specs/mcp`](../mcp/spec.md) (AL1 a AL4), las notas del contexto y el parser de `rag-eval` en [`specs/retrieval`](../retrieval/spec.md) (AL5, AL7), los hooks en [`specs/hooks`](../hooks/spec.md) (AL6) y el contrato en español en [`specs/quality`](../quality/spec.md). Lo que los comandos le imprimen a la persona está acá (CL1 a CL3 y CL5), y cada informe en la spec de su comando: [`specs/setup`](../setup/spec.md) (R7), [`specs/self-update`](../self-update/spec.md) (S11), [`specs/secrets`](../secrets/spec.md) (CL3) y [`specs/portability`](../portability/spec.md) (CL3).

**Origen:**
- [language-preference](../../changes/archive/2026-10-23-language-preference/proposal.md), archivado el 2026-10-23. Los ids de requisito son los de esa spec; acá están LP1 a LP3.
- [cli-language](../../changes/archive/2026-10-23-cli-language/proposal.md), archivado el 2026-10-23: lo que imprimen los comandos en el idioma preferido (CL1 a CL3 y CL5; CL4 está en [`specs/doctor`](../doctor/spec.md)).
- [protocol-block](../../changes/archive/2026-11-17-protocol-block/proposal.md), archivado el 2026-11-17, que sale en 0.88.0: sólo el cambio de LP2, que `doctor` suma `protocol_block` también sin preferencia, cuando hay un bloque (PB3 de [`specs/doctor`](../doctor/spec.md)).
- [cursor-review](../../changes/archive/2026-11-26-cursor-review/plan.md), archivado el 2026-11-26, sale en 0.96.0: RM1, el modelo del revisor, y el cambio de LP3, que sigue sin daemon salvo `--project`.
- [review-model-picker](../../changes/archive/2026-12-04-review-model-picker/plan.md), archivado el 2026-12-04, sale en 0.97.0 (su último arreglo, en 0.98.1): RM2, el selector de modelos, y el cambio de RM1, que lo abre cuando la entrada y la salida están en una terminal.

## Definiciones

- **Preferencia:** `<data>/preferences.json` de un perfil (`paths::preferences_file`), leído con éxito y con `language` puesto. Un archivo ausente, inválido o sin `language` es **sin preferencia**.
- **Idioma preferido:** el `language` de la preferencia, `es` o `en` (`Lang`, `crates/clawg-core/src/preferences.rs:21`). El **otro idioma** es el que no es el preferido.
- **Idioma del comando:** el idioma preferido del perfil del comando, leído una vez al empezar (`language`, `crates/clawg-cli/src/main.rs`, sobre `language_in`); `en` sin preferencia o con un archivo que no se puede leer.
- **Frase del CLI:** un texto que clawg compone para la persona y un comando imprime: un informe, un aviso, la frase que enmarca un fallo o el `message` de un hallazgo de `doctor`.
- **Causa técnica:** el `Display` de un error tipado, un error de SQLite, del sistema, de HTTP o del servidor de releases. No es una frase del CLI aunque vaya dentro de una.

## LP1. La preferencia y su archivo

`preferences.json` MUST tener la forma `{"version": 1, "language": "es"|"en"}`, con `language` opcional (`Preferences`, `preferences.rs:89`). Leerlo (`load`, `preferences.rs:113`) MUST rechazar una versión distinta de 1, un campo desconocido y un idioma que no sea `es` ni `en`. Un archivo ausente MUST dar «sin preferencia» sin error. `language_in` (`preferences.rs:124`) MUST loguear un archivo inválido y leerlo como sin preferencia. Escribirlo (`save`, `preferences.rs:137`) MUST pasar por un archivo temporal y un `rename` dentro del directorio de datos, creado privado como el resto (`private_dir`). El archivo MUST NOT estar en `memory.db`, en un snapshot ni en un export.

#### Escenario: ida y vuelta
- WHEN se escribe la preferencia `es` y se vuelve a leer
- THEN da `es`, y el texto es `{"version": 1, "language": "es"}` con salto de línea final

#### Escenario: lo que se rechaza
- WHEN el archivo dice `"version": 2`, `"lenguaje": "es"` o `"language": "fr"`
- THEN la lectura falla con un error que nombra el archivo y la causa, y quien lo lea como idioma obtiene «sin preferencia»

**Test:** `a_missing_file_is_no_preference`, `a_preference_round_trips`, `an_unknown_version_field_or_language_is_refused`, `an_invalid_file_reads_as_no_preference` y `saving_goes_through_a_temporary_file` (`preferences.rs`).

## LP2. Sin preferencia, lo de antes

Sin preferencia, las instrucciones del servidor, la lista de herramientas (salvo la descripción de LP10, [`specs/mcp`](../mcp/spec.md)), las respuestas de las herramientas, el contexto, lo que imprimen los hooks, el bloque que escribe `setup` y los hallazgos de `doctor` MUST ser los de antes de las preferencias, salvo `protocol_block`, que `doctor` suma siempre que el `CLAUDE.md` tenga un bloque ([`specs/doctor`](../doctor/spec.md), PB3). Un archivo inválido MUST NOT hacer fallar ningún comando, herramienta ni hook: el puente, `session-start`, `setup` y cada comando de CL3 lo leen con `language_in`, y sólo `doctor` lo nombra (LP14).

#### Escenario: nada cambia
- GIVEN un perfil sin `preferences.json`
- THEN `get_info().instructions` es la apertura de `protocol.md`, `session_start_text` da lo de antes, `setup` deja el bloque instalado `Unchanged` y `doctor` no tiene hallazgos `preferences`, y `protocol_block` sólo cuando hay un bloque

#### Escenario: un archivo roto
- GIVEN un `preferences.json` que no es JSON
- THEN el puente arranca y sus instrucciones son las de sin preferencia, `session-start` imprime lo de sin preferencia y `doctor` lo marca

**Test:** `without_a_preference_the_instructions_are_the_opening` (`server.rs`); `without_a_preference_session_start_says_what_it_said` (`hook.rs`); `an_invalid_file_reads_as_no_preference` (`preferences.rs`), la lectura que hacen todos; los tests de `server.rs`, `hook.rs`, `setup.rs`, `prompt_builder.rs` y `the_agent_contract_matches_its_file` con sus textos esperados de antes. Ningún test arranca el puente con un archivo roto.

## LP3. `clawg preferences`

`clawg preferences [--profile P]` MUST mostrar la preferencia o decir que no hay y que clawg usa el inglés. `clawg preferences set language es|en` MUST escribirla y `clawg preferences unset language` MUST quitarla, y las dos MUST decir que se aplica a las sesiones del cliente que se abran después y que `clawg setup claude-code` reescribe el bloque del protocolo. Un archivo inválido MUST hacer fallar `set` y `unset` con salida 1, nombrando la causa, sin tocarlo. Las frases del comando MUST salir en el idioma preferido después del cambio (en inglés sin preferencia), un `match` sobre `Lang` por frase (`crates/clawg-cli/src/preferences.rs`). MUST NOT necesitar el daemon ni abrir el store, salvo `--project` de `review-model` (RM1).

#### Escenario: fijar y quitar
- WHEN se corre `clawg preferences set language es --profile dev`
- THEN `preferences.json` del perfil dev dice `es`, la salida está en español y nombra la sesión nueva y `clawg setup claude-code`
- WHEN se corre después `clawg preferences unset language --profile dev`
- THEN el archivo no tiene `language` y la salida está en inglés

**Test:** `preferences_parses_set_and_unset` (`cli.rs`); `the_preferences_command_speaks_the_language_it_sets` (`preferences.rs` de `clawg-cli`); `preferences_set_and_unset_write_the_profiles_file` (`tests/binary.rs`).

## RM1. El modelo del revisor

`clawg preferences set review-model [MODEL] [--project] [--cursor PATH]` y `clawg preferences unset review-model [--project]` MUST fijar y quitar el modelo que usa `clawg review` ([`specs/review`](../review/spec.md), RV3). Sin `--project` es el del perfil; con `--project`, el del proyecto de la carpeta, cuyo id da el daemon, que se arranca si no corre.

El modelo se guarda en `<data>/review.json`, no en `preferences.json`: `{"version": 1, "model": …, "projects": {"<project_id>": …}}`, con `deny_unknown_fields`, escrito con un archivo temporal y un rename. Así un clawg anterior, que rechaza una clave que no conoce de `preferences.json`, sigue leyendo el idioma. Un archivo ausente es sin preferencia. Uno roto, de otra `version` o con un modelo que no es un id (la regla de abajo, también para uno editado a mano), MUST hacer fallar `set` y `unset` con 1 sin tocarlo, y `clawg preferences` sin acción MUST salir con 1 nombrando la causa.

`MODEL` MUST guardarse en minúsculas y sólo si es de 1 a 64 caracteres de `[a-z0-9._-]`. Cuando el CLI de Cursor (`--cursor`, o donde lo deja su instalador) responde a `--list-models`, un `MODEL` que no está en su lista MUST rechazarse con 1 sin cambiar nada; si no responde, MUST guardarse avisando que no se pudo comprobar.

Sin `MODEL` y sin lista MUST salir con 2 sin cambiar nada, diciendo que se pase `MODEL`. Con lista, cómo se pide el modelo depende de dónde están la entrada y la salida:

- Las dos en una terminal: MUST abrirse el selector (RM2). Si la terminal no se deja leer tecla por tecla, MUST pedirse como en el caso siguiente.
- La entrada en una terminal y la salida no: MUST imprimirse la lista numerada, con `*` en el modelo vigente, y leerse un número o un id.
- La entrada fuera de una terminal: MUST imprimirse la lista numerada y salir con 2 sin cambiar nada, diciendo que se pase `MODEL`.

`clawg preferences` sin acción MUST mostrar, después del idioma, el modelo del perfil, o `gpt-5.3-codex-high` como el de por defecto, y el de cada proyecto. Cada frase MUST salir en el idioma preferido, un `match` sobre `Lang` por frase.

**Tests:** `the_review_preferences_round_trip`, `a_broken_or_newer_file_is_refused`, `a_model_is_kept_only_as_an_id`, `the_model_list_is_read_from_the_cursor_output`, `a_choice_is_a_number_or_an_id_of_the_list`, `every_sentence_is_in_both_languages` en `crates/clawg-cli/src/review/prefs.rs`; `the_preferences_show_the_review_model` en `crates/clawg-cli/src/preferences.rs`; `preferences_parses_set_and_unset` en `cli.rs`; `the_review_model_is_set_and_unset_for_the_profile_and_the_project`, `a_review_model_outside_the_list_is_refused`, `a_review_model_is_kept_when_the_list_cannot_be_read`, `choosing_a_review_model_without_a_terminal_lists_them_and_exits_2`, `a_review_model_set_on_a_broken_file_changes_nothing`, `preferences_set_and_unset_write_the_profiles_file` en `tests/binary.rs`; `the_picker_needs_both_ends_on_a_terminal` en `crates/clawg-cli/src/review.rs`.

## RM2. El selector de modelos

El selector MUST mostrar los modelos de la lista en tres pasos como mucho: las familias, las versiones de una familia y los modelos de una versión. Una familia con una sola versión MUST abrir directo sus modelos.

- La familia de un modelo MUST ser las letras con que empieza su nombre (`GPT-5.5 1M` → `GPT`, `Codex 5.3 High` → `Codex`), o la primera palabra de su id cuando el nombre no empieza con una letra. Ninguna tabla nombra las familias: la lista del CLI cambia con cada versión suya.
- Una versión MUST reunir los modelos de una familia cuyo id sólo difiere en las palabras finales de esfuerzo y velocidad (`none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `extra`, `max`, `fast`, `thinking`), y MUST llamarse como las palabras iniciales que comparten sus nombres.
- Familias, versiones y modelos MUST conservar el orden de la lista, y cada modelo MUST estar en una sola versión.

Al abrirse, el cursor MUST estar sobre la familia del modelo vigente y, al entrar a ella y a su versión, sobre la versión y el modelo vigentes. `↑` y `↓` MUST mover el cursor una fila y dar la vuelta en los extremos. Enter o Espacio MUST abrir la familia o la versión del cursor. En los modelos, Enter o Espacio MUST marcar el del cursor sin elegirlo: sólo otra pulsación sobre el marcado MUST elegirlo, y sobre otro modelo MUST pasar la marca a ése. Esc, `←` o Retroceso MUST volver un paso y borrar la marca, y en las familias MUST cancelar. `q`, en minúscula o en mayúscula, o Ctrl-C MUST cancelar desde cualquier pantalla. Cualquier otra tecla o secuencia MUST ignorarse entera, y un Esc MUST NOT llevarse consigo el Esc o el Ctrl-C que lo sigue en la misma lectura. Una cancelación MUST decir que no se cambió nada, salir con 0 y dejar `review.json` como estaba.

La fila del cursor MUST dibujarse en negrita e invertida; la familia, la versión y el modelo vigentes, en intensidad normal y con «en uso»; un modelo marcado, en intensidad normal; el resto, atenuado. No se usa ningún color. Cada modelo MUST llevar `○`, o `●` el marcado, con su nombre y su id. La pantalla de modelos MUST decir que la primera pulsación marca y que otra sobre el marcado confirma. Un cuadro MUST tener como mucho las filas de la terminal y ninguna línea más ancha que sus columnas, con la fila del cursor a la vista y, cuando las filas no entran, cuántas quedan arriba y abajo. El título y la ayuda se dibujan mientras entren junto a tres filas de la lista; en una terminal más baja van sólo las filas, con las dos líneas de cuántas quedan mientras haya tres líneas, y con menos de tres, las filas solas.

El selector MUST dibujarse en la pantalla alterna de la terminal y, al terminar, devolver la que había y los modos de la terminal como estaban. Las teclas se leen sin esperar una línea y sin eco: en Windows con la entrada de terminal virtual de la consola, que entrega las flechas como las secuencias de una terminal de Unix, y en Unix con un `termios` sin `ICANON`, `ECHO` ni `ISIG`. Ningún test corre sobre una terminal real: el selector se prueba sobre una terminal de mentira, y los modos y la pintura de un cuadro, como funciones puras.

Límites conocidos: un Esc se reconoce por llegar solo al final de una lectura, así que una flecha que una terminal lenta parta entre dos lecturas se lee como Esc, que vuelve un paso o cancela sin cambiar nada. El ancho de una línea se cuenta en caracteres, no en columnas de pantalla, y `○ ● › ↑ ↓` ocupan dos columnas en algunas terminales de Asia oriental.

**Tests:** `a_family_is_named_by_the_letters_its_model_names_start_with`, `a_version_holds_the_ids_that_differ_only_in_effort_and_speed`, `a_version_is_labelled_by_the_words_its_names_share`, `every_listed_model_is_in_one_version_in_the_order_listed`, `the_picker_opens_on_the_family_in_use`, `the_cursor_moves_and_wraps`, `a_family_opens_its_versions_or_its_only_versions_models`, `a_model_is_marked_first_and_chosen_on_the_second_press`, `marking_another_model_moves_the_mark`, `back_leaves_one_step_and_cancels_at_the_families`, `quitting_cancels_from_any_screen`, `the_family_in_use_is_brighter_and_the_cursor_brightest`, `each_model_has_a_circle_filled_when_marked`, `the_help_says_the_second_press_confirms`, `a_frame_fits_the_terminal_and_keeps_the_cursor_in_view`, `keys_are_read_from_the_bytes_a_terminal_sends`, `the_picker_runs_over_a_terminal_until_a_choice_or_a_cancel` en `crates/clawg-cli/src/review/picker.rs`; `a_frame_is_painted_from_the_top_with_its_tones`, `the_console_modes_for_the_picker` (sólo Windows), `the_termios_for_the_picker` (sólo Unix) en `crates/clawg-cli/src/review/terminal.rs`; `a_cancelled_choice_says_nothing_changed`, `a_chosen_model_is_kept_for_the_profile_or_the_project` en `crates/clawg-cli/src/review.rs`.

## CL1. El idioma del comando

Cada comando de la lista de CL3 MUST leer el idioma del comando del directorio de datos de su perfil antes de imprimir, una sola vez. Un `preferences.json` inválido MUST dar `en` y MUST NOT cambiar el código de salida del comando.

#### Escenario: un archivo roto
- GIVEN un perfil con `preferences.json` que no es JSON
- WHEN se corre `clawg doctor`
- THEN los `message` salen en inglés, el hallazgo `preferences` es `warn` `invalid` y el código de salida es el que da el resto de los hallazgos

**Test:** `doctor_names_a_broken_preferences_file` y `stop_speaks_the_preferred_language`, con un `preferences.json` roto (`tests/binary.rs`).

## CL2. Sin preferencia, lo de antes

Con el idioma del comando `en`, cada frase del CLI MUST ser idéntica, byte a byte, a la de antes de las preferencias.

#### Escenario: nada cambia
- GIVEN un perfil sin `preferences.json`
- THEN los informes de `setup`, `update`, `secrets`, `purge`, `export`, `import`, `restore`, `undelete`, `outbox`, `projects`, `memories`, `stop` y los `message` de `doctor` son los de antes

**Test:** los tests de cada informe anteriores a las preferencias pasan con `Lang::En` sin cambiar el texto que esperan.

## CL3. Las frases en el idioma del comando

Con el idioma del comando `es`, cada frase del CLI de estos comandos MUST estar en español, un `match` sobre `Lang` por frase en la función que compone el informe: `doctor` (cada `message`, [`specs/doctor`](../doctor/spec.md) CL4), `update` (el informe de éxito, el de fallo y el de `--check`, [`specs/self-update`](../self-update/spec.md) S11), `setup` (cada línea del informe, [`specs/setup`](../setup/spec.md) R7), `secrets` y `purge` (los informes y las negativas sin `--yes`, [`specs/secrets`](../secrets/spec.md) CL3), `export` e `import` ([`specs/portability`](../portability/spec.md) CL3), `restore`, `undelete`, `outbox retry|discard`, `projects add|move`, `sharing` (la política que imprime, que compone `SharingPolicy::render` en `clawg-core`, la negativa de ocultar a un agente de sí mismo y la frase que enmarca un archivo inválido), `metrics report` (la falta del archivo o de la métrica), `memories` (las listas vacías, el pie de cada listado, el resumen de `stats`, la falta de daemon y el aviso de versión) y `stop`. El español es neutro, con imperativo de tú en los pasos («ejecuta `clawg stop`»).

Una causa técnica MUST ir tal cual dentro de la frase. Los identificadores (`check_id`, `reason_code`, `severity`, `evidence`, `safe_next_step`, las claves de cada JSON, los valores de `state`, los tipos de memoria), los comandos entre comillas invertidas, los ids, las rutas, los códigos de salida y lo que un comando lista como datos (el texto de una fila, las columnas de `memories list`, las etiquetas de `memories show`) MUST NOT cambiar. La ayuda y los errores de `clap`, los logs, `clawg serve`, `clawg path` (que no tiene perfil) y `scripts/install.ps1` quedan en inglés.

#### Escenario: el informe de un purge
- GIVEN el idioma del comando `es`
- WHEN `clawg purge 7 --yes` borra la fila y revive la #3
- THEN la salida empieza por `se purgó la memoria #7` y nombra `#3`, con los mismos ids que en inglés

#### Escenario: una causa técnica
- GIVEN el idioma del comando `es` y una actualización que falla al bajar el binario por `the download does not match SHA256SUMS`
- THEN la primera línea está en español y contiene `the download does not match SHA256SUMS` tal cual

**Test:** `the_secrets_report_speaks_spanish`, `the_purge_report_speaks_spanish` (`secrets.rs`), `the_update_reports_speak_spanish` (`update/report.rs`), `the_report_names_the_versions` (`update/mod.rs`), `the_setup_report_speaks_spanish` (`setup.rs`), `the_export_report_agrees_with_its_numbers_in_both_languages` (`export.rs`), `the_import_report_speaks_spanish` (`import.rs`), `the_move_report_speaks_spanish` (`projects.rs`), `the_restore_lines_speak_spanish` (`restore.rs`), `the_undelete_report_speaks_spanish` (`undelete.rs`), `the_outbox_reports_speak_spanish` (`outbox.rs`), `the_sharing_command_speaks_spanish` (`sharing.rs`), `a_missing_file_or_metric_is_named_in_spanish` (`metrics.rs`), `the_viewer_speaks_spanish` (`memories.rs`), `render_lists_one_exclusion_per_line` (`clawg-core`, `memory/domain/sharing.rs`); `stop_speaks_the_preferred_language` (`tests/binary.rs`).

## CL5. Concordancia

Una frase del CLI con un número MUST concordar con él en cada idioma: singular con uno, plural con otro número. Donde el español pide una concordancia que el inglés no, la rama `Lang::Es` la escribe aparte.

#### Escenario: una memoria y varias
- WHEN `clawg secrets` encuentra una fila con un secreto, y después dos
- THEN en `es` dice `1 memoria guarda un secreto` y `2 memorias guardan un secreto`

**Test:** `the_secrets_report_speaks_spanish` (`secrets.rs`), `the_export_report_agrees_with_its_numbers_in_both_languages` (`export.rs`) y `a_finding_in_spanish_agrees_with_its_number` (`doctor/checks.rs`), con uno y con varios.
