# review — Especificación

Fuente de verdad del comportamiento actual de `clawg review`: el CLI de Cursor revisa un cambio a ciegas, sin la memoria del perfil, y lee el código con una configuración que le niega la herramienta `Write`. Eso no hace de la revisión una de sólo lectura: un comando de `--allow` puede escribir por otro camino, y los hooks del repo revisado corren (ver Límites conocidos). La corrida queda registrada como una sesión, y el informe de una revisión `completed` queda guardado como una memoria de hallazgos sin verificar cuando la carpeta tiene un proyecto y el guardado sale bien (RV5) (`crates/clawg-cli/src/review.rs`). Quien la lanza, el orquestador, lee el informe y decide qué hacer con él.

**Origen:**
- [cursor-review](../../changes/archive/2026-11-26-cursor-review/plan.md), archivado el 2026-11-26, sale en 0.96.0.
- [review-memory](../../changes/archive/2026-11-30-review-memory/plan.md), archivado el 2026-11-30, sale en 0.98.0: la revisión a ciegas (RV2) y el informe guardado (RV5).

## Definiciones

- **CLI:** el CLI de Cursor (`agent`). `--cursor` lo nombra. Sin `--cursor`, es `%LOCALAPPDATA%\cursor-agent\agent.cmd` en Windows y `agent` en el `PATH` en los demás sistemas.
- **Carpeta del revisor:** `<data>/review/cursor`, el home que el CLI recibe en `USERPROFILE` y `HOME`. Su `.cursor/` se escribe en cada corrida, y ahí quedan los chats del CLI.
- **Stream:** lo que el CLI escribe en stdout con `--output-format stream-json`, una línea JSON por evento. La línea `init` (`type` `system`, `subtype` `init`) trae el `session_id`. La línea `result` trae el informe (`result`), `is_error` y `usage` (`inputTokens`, `outputTokens`, `cacheReadTokens`, `cacheWriteTokens`, `reasoningTokens`), que el CLI no documenta.

## RV1. La entrada

`clawg review --instructions FILE [--model MODEL] [--resume SESSION] [--allow COMMAND]... [--agent NAME] [--cursor PATH] [--profile P]` MUST leer el mensaje de stdin. Con un mensaje vacío, o un stdin que es una terminal, MUST salir con 2 sin lanzar nada.

El prompt MUST ser el texto de `FILE` sin el frontmatter de su principio (`---` … `---`), una línea en blanco y el mensaje, y llegarle al CLI por stdin.

`--agent` es por defecto `cursor-review`, y `--allow` es por defecto `git diff`, `git log` y `git show`. Un `--allow` dado reemplaza ese valor por defecto.

**Tests:** `the_prompt_is_the_instructions_without_frontmatter_and_the_message` en `review.rs`; `review_requires_its_instructions`, `review_takes_its_model_resume_agent_and_cursor`, `review_allows_git_diff_log_and_show_by_default` en `cli.rs`; `a_review_without_a_message_is_refused` en `crates/clawg-cli/tests/binary.rs`.

## RV2. La carpeta del revisor

Antes de lanzar el CLI, `clawg review` MUST crear la carpeta del revisor y su `.cursor/` como directorios privados (`ensure_private_dir`), y escribir:

- `mcp.json`, sin ningún servidor (`{"mcpServers": {}}`). La revisión es a ciegas: la memoria guarda el razonamiento de las sesiones que escribieron el cambio.
- `cli-config.json`, que:
  - no permite ninguna herramienta MCP, así que también se rechaza un servidor que registre el repo revisado;
  - permite un `Shell(<comando>)` por cada `--allow`;
  - niega `Write(**)` y `Shell(* --output*)`: con `--output=<archivo>`, en cualquier lugar del comando, `git diff`, `git log` y `git show` truncan y escriben el archivo que nombra.
- `hooks.json`, con `"version": 1` y ningún hook.

**Tests:** `the_cursor_mcp_file_has_no_server`, `the_cursor_config_allows_no_memory_tool`, `the_cursor_hooks_file_has_no_hook` en `review.rs`; `a_review_runs_the_cursor_cli_and_records_its_session` en `binary.rs`.

## RV3. La corrida

El CLI MUST correr con `-p --trust --approve-mcps --output-format stream-json --workspace <carpeta> --model <modelo>`, más `--resume` cuando se da, y nunca con `--force`. Corre en la carpeta donde corre `clawg review`, con `USERPROFILE` y `HOME` en la carpeta del revisor, y con `PSModuleAnalysisCachePath` dentro de ella. El shell donde el CLI corre los comandos no recibe `LOCALAPPDATA`, y sin esa variable PowerShell escribe su caché en `Microsoft/Windows/PowerShell/` de la carpeta revisada.

Antes de lanzarlo, `clawg review` MUST arrancar el daemon del perfil si no corre y registrar el proyecto de esa carpeta. Al llegar la línea `init`, MUST registrar la sesión: su agente, ese proyecto, cliente `cursor` y `source` `startup`, o `resume` con `--resume` ([`specs/metrics`](../metrics/spec.md), SU13).

Al terminar, MUST cerrar la sesión con:

- `completed` si el CLI salió con 0 y su `result` no trae `is_error`, y `error` en otro caso;
- los tokens del `usage`, cero los que faltan;
- el modelo, que se le pasa siempre al CLI: `--model` en minúsculas, si no el que eligió el proyecto de la carpeta, si no el del perfil ([`specs/preferences`](../preferences/spec.md), RM1), y si no `gpt-5.3-codex-high`;
- el veredicto.

El veredicto es la última línea no vacía del informe cuando es `CLEAN`, `WARNINGS` o `BLOCKED` (sin importar mayúsculas, con o sin `` ` `` o `**`). Si no, es `none`.

Un `review.json` que no se puede leer MUST hacer salir con 1, nombrándolo, sin lanzar el CLI: no se corre un modelo que nadie eligió.

Un CLI que termina sin escribir la línea `init` MUST NOT dejar ninguna fila. `clawg review` muestra entonces su stderr y sale con 1.

**Tests:** `the_cursor_arguments_follow_the_options`, `the_cursor_runs_with_the_review_folder_as_its_home_and_powershell_cache`, `the_init_line_gives_the_session`, `the_result_line_gives_the_report_and_the_usage`, `a_missing_usage_reads_as_zero`, `other_lines_are_skipped`, `a_verdict_is_read_from_the_last_line`, `a_report_without_a_verdict_line_reads_as_none`, `the_model_is_the_flag_then_the_project_then_the_profile_then_the_default` (`review/prefs.rs`), `the_cursor_cli_is_found_where_its_installer_puts_it`, `a_missing_cursor_cli_names_the_option` en `review.rs`; `a_review_runs_the_cursor_cli_and_records_its_session`, `a_review_whose_cursor_fails_ends_its_session_as_error`, `a_review_whose_cursor_fails_before_starting_leaves_no_row`, `a_resumed_review_starts_as_resume`, `a_review_uses_the_preferred_model`, `a_review_with_a_broken_review_file_is_refused` en `binary.rs`.

### El límite de uso

Cursor cuenta el uso en dos grupos: sus modelos, los que llevan la palabra `grok` o `composer` entre los guiones de su id, y todos los demás, `auto` incluido (`crates/clawg-cli/src/review/fallback.rs`). Cuando una corrida no termina `completed` y su stderr, o su informe marcado `is_error`, dicen `usage limit`, sin importar mayúsculas, `clawg review` MUST:

- cerrar la sesión de esa corrida, si la empezó, como `error` con su modelo y sus tokens;
- decir en stderr qué modelo llegó al límite y con cuál corre otra vez;
- correr una sola vez más con el modelo del otro grupo: `grok-4.7-high` para un modelo de afuera, `gpt-5.3-codex-high` para uno de Cursor. Vale también con `--model`.

El segundo intento empieza una sesión nueva, sin `--resume` y con `source` `startup`, aunque el primero lo llevara, porque la sesión que se reanudaba es la del modelo agotado. Desde ahí sigue como cualquier corrida: su informe, su sesión, su guardado y su código de salida. Si también llega al límite, sale con 1 sin un tercer intento. Cualquier otro error no se reintenta.

Ni `review.json` ni `review-model` cambian, y no se guarda qué grupo está agotado: cada revisión prueba primero el modelo elegido.

**Tests:** `grok_and_composer_are_one_group`, `any_other_model_is_the_other_group`, `an_external_model_falls_back_to_grok`, `a_cursor_model_falls_back_to_the_default`, `only_the_usage_limit_is_read_as_one`, `the_fallback_line_names_both_models_in_both_languages` en `review/fallback.rs`; `a_review_at_its_limit_runs_the_other_groups_model`, `a_review_at_its_limit_records_the_failed_try`, `a_review_at_its_limit_records_the_fallback`, `a_review_at_its_limit_says_which_model_it_used`, `a_review_with_both_groups_at_their_limit_stops`, `a_review_that_fails_for_another_reason_is_not_retried`, `a_resumed_review_at_its_limit_starts_a_new_session`, `a_review_with_a_model_flag_falls_back_too`, `a_finished_review_that_quotes_the_limit_is_not_retried`, `a_review_whose_cli_says_the_limit_only_on_stderr_falls_back` en `binary.rs`.

## RV4. La salida

`clawg review` MUST imprimir en stdout el informe, una línea en blanco y la línea `clawg review: session <id> · model <modelo> · verdict <VEREDICTO> · <s> s · tokens <n> in, <n> out, <n> cache read · memory #<id> · next round: --resume <id>`, en el idioma de la preferencia del perfil. Cuando el informe no se guardó (RV5), dice `memory not saved` en lugar de `memory #<id>`.

MUST salir con 0 cuando la sesión cerró `completed`. Con `error`, MUST salir con 1 y mostrar el stderr del CLI. Después de un límite de uso (RV3), el informe, la línea y el código de salida son los del segundo intento.

**Tests:** `the_summary_line_names_the_saved_memory` en `review.rs`; `a_review_runs_the_cursor_cli_and_records_its_session` en `binary.rs`.

## RV5. El informe guardado

Cuando la sesión cierra `completed` y el informe no está vacío, `clawg review` MUST guardarlo antes de cerrar la sesión, así el daemon ata la memoria a esa sesión y la cuenta en sus `saves`. Se guarda con `POST /v1/memories`, como `--agent`, en el proyecto de la carpeta, tipo `semantic_fact`, importancia 3 y sin `topic_key`. Cada ronda con `--resume` guarda su propio informe.

La memoria MUST estar en el idioma de la preferencia del perfil (inglés sin preferencia) y tener estas partes, en este orden:

1. Una primera línea que la nombra como hallazgos sin verificar de una revisión de clawg review, con el veredicto, el modelo y la sesión.
2. La advertencia de que la reportó un revisor que no leyó la memoria, y de que cada hallazgo es una sospecha hasta comprobarlo contra el código.
3. El mensaje de la revisión: qué se revisó.
4. El informe.

Una memoria de más de `MAX_CONTENT_BYTES` MUST cortarse en el borde de un carácter, sin tocar la primera línea ni la advertencia. Primero se corta el mensaje, que conserva a lo sumo un cuarto del lugar salvo que el informe le deje más, con una nota que dice que se cortó; después, si todavía no entra, el informe, con una nota que dice que el informe se cortó. Un mensaje largo nunca deja afuera los hallazgos.

Una sesión `error` MUST NOT guardar nada. Sin proyecto para la carpeta tampoco se guarda, porque una memoria sin proyecto llega a todos. Un guardado que falla, o que el daemon deja en cola sin ninguna pieza guardada, MUST decirse en stderr, y MUST NOT cambiar el código de salida.

**Tests:** `the_saved_report_opens_with_what_it_is`, `the_saved_report_says_its_findings_are_unverified`, `the_saved_report_speaks_the_profiles_language`, `a_long_report_is_cut_to_fit_a_save`, `a_long_message_leaves_room_for_the_report` en `review.rs`; `a_review_saves_its_report_in_the_project`, `a_review_whose_cursor_fails_ends_its_session_as_error` en `binary.rs`.

## Límites conocidos

- Un comando de `--allow` que escribe por otro camino que `--output` no se niega: lo que se permite es lo que pasa el orquestador.
- `Shell(* --output*)` también niega un comando permitido que use un flag que empieza con `--output`, como `--output-format`.
- Si el daemon no da un proyecto para la carpeta, la fila queda sin proyecto y el informe no se guarda.
- Dos `clawg review` a la vez en el mismo perfil escriben los mismos archivos de la carpeta del revisor: con `--allow` o `--agent` distintos, uno puede correr con los del otro.
- Un `.cursor/mcp.json` o `.cursor/hooks.json` del repo revisado también se carga. Sus servidores arrancan, pero `cli-config.json` rechaza cada llamada a sus herramientas. Sus hooks sí corren.
- El informe guardado lleva los hallazgos tal como los escribió el revisor, también los que después resultan falsos. Una ronda posterior no cambia ni reemplaza el informe de la anterior.
- Si quien lanza `clawg review` lo corta, la fila queda abierta hasta que cierra con `idle`, sin tokens, y los procesos del CLI siguen vivos.
- El login del CLI con otro home sólo se comprobó en Windows.
- `usage` no está en la documentación del CLI: si deja de venir, los tokens se cuentan como cero.
- Si Cursor deja de ofrecer `gpt-5.3-codex-high`, una revisión sin preferencia falla como un CLI que no arranca.
- El grupo de un modelo se deduce de su id, y el texto del límite no está documentado: si Cursor cambia uno u otro, una revisión en el límite falla como antes, sin segundo intento.
- Después de un respaldo, la línea sugiere `--resume` con la sesión del respaldo, pero esa ronda corre con el modelo elegido: si sigue en su límite, gasta un intento y el respaldo empieza otra sesión, sin el contexto de la ronda anterior. Para seguir con el respaldo, la ronda siguiente lo nombra con `--model`.
- Una revisión en el límite gasta el primer intento antes del respaldo (13 s en una corrida medida). Con el grupo de Cursor agotado, el respaldo sólo se probó con el CLI de prueba.
- La preferencia de un proyecto está bajo su id: después de unir o borrar el proyecto ya no aplica.
