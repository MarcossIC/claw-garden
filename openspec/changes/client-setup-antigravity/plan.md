# client-setup-antigravity — Plan

Corre en: nube (los pasos 1 a 6 con el embedder falso y pruebas de shell en Linux y Windows en CI) · Necesita a la persona: para aprobar este plan y para la comprobación final en local con Antigravity real (que toca `~/.gemini/config/`)

## Problema

`clawg` automatiza la conexión de Claude Code y Cursor, pero no conoce a Antigravity:

- `SetupClient` sólo tiene `ClaudeCode` y `Cursor` (`crates/clawg-cli/src/cli.rs:1149-1153`), y el despacho de `Command::Setup` sólo atiende esos dos clientes (`crates/clawg-cli/src/main.rs:343-361`). Conectar Antigravity exige editar a mano `~/.gemini/config/mcp_config.json`, `~/.gemini/config/hooks.json` y el bloque de protocolo.
- `HookClient` sólo tiene `ClaudeCode` y `Cursor` (`crates/clawg-cli/src/cli.rs:1142-1146`). `HookInput` lee los campos en `snake_case` de esos dos clientes (`crates/clawg-cli/src/hook.rs:108-149`), mientras que los hooks de Antigravity envían JSON en `camelCase` (`conversationId`, `workspacePaths`, `transcriptPath`, `invocationNum`, `continuationActive`, `terminationReason`, `cwd`), corren con el directorio de trabajo fijado en la carpeta de `hooks.json` (`~/.gemini/config/`) y exigen salida estricta protojson (`{"injectSteps":[{"systemMessage":{"systemMessage":...}}]}` en `SessionStart`/`PreInvocation`, y `{"decision":"continue","reason":...}` en `Stop`), distinta tanto de `hookSpecificOutput` (Claude Code) como de `additional_context` (Cursor) (`envelope`, `crates/clawg-cli/src/hook.rs:330-345`; `stop_block`, `hook.rs:765-767`).
- `crates/clawg-core/src/metrics/sessions.rs:38` fija el conjunto cerrado `CLIENTS: [&str; 2] = ["claude-code", "cursor"]`. Cualquier sesión registrada con `client = "antigravity"` colapsaría hoy a `"other"` al pasar por `label(&CLIENTS, client)` (`crates/clawg-cli/src/daemon/api/sessions.rs:133`).
- `clawg doctor` sólo revisa si está instalado el hook de Cursor para `hooks.runs` (`crates/clawg-cli/src/doctor/mod.rs:218-219`, `crates/clawg-cli/src/doctor/checks.rs:1150-1187`) y sólo revisa la frescura del bloque de protocolo de `~/.claude/CLAUDE.md` (`doctor/mod.rs:186, 349-375`).

## Objetivo y fuera de alcance

Sirve al **objetivo 4** (ser compartido entre agentes, con control del usuario sobre qué ve cada uno): Antigravity pasa a ser un cliente de primera clase con agente fijado (`antigravity`), su propia entrada en `sharing.json`, inyección automática de contexto, recordatorio de guardado, pedido de `session_summary` y métricas propias de sesión.

Entra:
- `clawg setup antigravity [--profile P] [--dry-run] [--remove] [--protocol full|short|lean|off]`: configuración global en `~/.gemini/config/mcp_config.json`, `~/.gemini/config/hooks.json` y `~/.gemini/config/GEMINI.md`, con `plan` puro, `apply` atómico, copias previas rotadas en `<data>/backups/setup/`, preservación de symlinks y permisos, detección de conflictos sin sobrescribir y reporte en inglés y español.
- `clawg hook session-start|user-prompt-submit|stop|session-end|post-tool-use|post-tool-use-failure --agent <A> --client antigravity [--profile P]`: lectura del contrato `camelCase` de Antigravity, salida estricta protojson, aviso de bloque `stale` de `~/.gemini/config/GEMINI.md` en `session-start` y registro en `hook-runs.jsonl` / `hook-events.jsonl`.
- `"antigravity"` en el conjunto cerrado `CLIENTS` de sesiones en `clawg-core`.
- `clawg doctor`: detección del hook `SessionStart` de Antigravity para `hooks.runs` (`not_run` cuando no hay corridas) y chequeo de frescura del bloque en `~/.gemini/config/GEMINI.md` cuando existe un bloque, un marcador suelto o el hook de Antigravity instalado con preferencia de idioma.
- Actualización de `openspec/specs/setup/spec.md`, `openspec/specs/hooks/spec.md`, `openspec/specs/doctor/spec.md`, `openspec/specs/metrics/spec.md`, `docs/reference/commands.md` y `README.md`.

Fuera de alcance, aunque esté cerca:
- `--local` / `--path DIR` (`.agents/hooks.json` por repositorio): se rechaza con salida 1 y error propio (`SetupError::FolderForAntigravity`), como en `setup cursor`.
- `--telemetry`: Antigravity no usa las variables OTLP de Claude Code; se rechaza con salida 1 (`SetupError::TelemetryForAntigravity`), como en `setup cursor`.
- Ruta legacy `~/.gemini/antigravity/mcp_config.json` y archivo raíz `~/.gemini/GEMINI.md`.
- Empaquetado como plugin en `~/.gemini/config/plugins/`.
- Chequeo del registro MCP de Antigravity en `clawg doctor` (`mcp` sigue mirando `.claude.json`), importación de memoria nativa de Antigravity y lectura de transcripts de Antigravity en `clawg usage`.
- `PostToolUse` / `tool-failures`: el `PostToolUse` de Antigravity no recibe la salida de la herramienta ni soporta `additionalContext`, por lo que `setup antigravity` no lo instala y `--client antigravity` no toca `tool-failures.jsonl`.
- `SessionEnd`: Antigravity no expone un evento de cierre de sesión; sus sesiones cierran por `idle` a las 6 horas (`IDLE_CLOSE_MS`, `crates/clawg-core/src/metrics/sessions.rs:20`).
- Contrato del agente (`agent_contract.json`, `agent_contract.es.json`), `memory.db`, ranking y subida de versión / archivo del cambio.

## Decisión

### D1. Ubicación global estándar frente a plugin nativo o ruta legacy

- **Elegido: archivos globales estándar en `~/.gemini/config/`** (`mcp_config.json`, `hooks.json` y `GEMINI.md`). Es el directorio global actual de Antigravity (CLI, App y extensiones actuales), sigue exactamente el patrón de `setup cursor` y `setup claude-code` (archivos editables en sitio, inspeccionables desde `/mcp` y `/hooks`, con backups atómicos y claves ajenas preservadas) y evita prefijado automático de herramientas MCP que Antigravity puede aplicar a plugins.
- Alternativa: plugin nativo en `~/.gemini/config/plugins/clawg[-dev]/`. Aísla la configuración de los JSON globales del usuario, pero introduce el ciclo de habilitación de plugins en `config.json`, puede cambiar el namespace de las herramientas MCP y se aparta del modelo uniforme de `setup`.
- Alternativa: ruta legacy `~/.gemini/antigravity/mcp_config.json`. Sólo aplica a versiones anteriores del IDE y queda fuera de la ubicación unificada actual.

### D2. Bloque de protocolo en `~/.gemini/config/GEMINI.md` con `--protocol`

- **Elegido: escribir el bloque del protocolo entre los mismos marcadores y sellos en `~/.gemini/config/GEMINI.md`, con `--protocol full|short|lean|off` (por defecto `lean`).** Mantiene todo lo de Antigravity contenido bajo `~/.gemini/config/` sin tocar `~/.gemini/GEMINI.md` (que también leen instalaciones de Gemini CLI), reutiliza `find_block`, `install_block`, `remove_block` y `freshness` de `setup.rs:744-912`, asegura que el agente tenga las secciones de `session_summary` y `topic_key` incluso si el cliente acorta las instrucciones MCP, y conserva el bloque en `--remove` mientras el otro perfil siga registrado en `mcp_config.json`.
- Alternativa: escribir en `~/.gemini/GEMINI.md`. Existe en máquinas con Gemini CLI previo y mezclaría reglas de dos herramientas distintas.
- Alternativa: no escribir bloque de protocolo (como `setup cursor`). Reduce archivos tocados, pero pierde las reglas de `session_summary` y compactación fuera del hook `Stop`.

### D3. Eventos de hook instalados y formato de `hooks.json`

- **Elegido: instalar `SessionStart`, `PreInvocation` y `Stop` bajo una clave top-level con el nombre del perfil (`"clawg"` para `prod`, `"clawg-dev"` para `dev`), cada evento como lista plana de handlers `{"type":"command","command":<línea>,"timeout":5}`.**
  - `SessionStart` corre `hook session-start --agent antigravity --client antigravity --profile P`.
  - `PreInvocation` corre `hook user-prompt-submit --agent antigravity --client antigravity --profile P`. Como `PreInvocation` se dispara antes de **cada** llamada al modelo dentro del turno, el hook ignora de inmediato (sin llamar al daemon ni escribir `hook-events.jsonl`) toda entrada con `invocationNum > 0`. En `invocationNum == 0` (o ausente, porque protojson puede omitir el cero por defecto) actúa como `user-prompt-submit`: registra la sesión si el daemon arrancó tarde y recuerda guardar tras 30 minutos sin saves.
  - `Stop` corre `hook stop --agent antigravity --client antigravity --profile P`. Pide el resumen una sola vez por sesión devolviendo `{"decision":"continue","reason":<pedido>}`, y deja terminar al agente sin consultar al daemon si `continuationActive == true` o si `terminationReason` está presente y es distinto de `"NO_TOOL_CALL"` (por ejemplo `"USER_CANCELED"` o `"ERROR"`).
  - Usar la clave top-level del perfil (`clawg` / `clawg-dev`) deja convivir `prod` y `dev` sin pisarse; la detección de conflictos revisa además cualquier otro grupo top-level de `hooks.json` que contenga un hook de clawg del mismo evento y perfil.
- Alternativa: instalar sólo `SessionStart` o `SessionStart + Stop`. Evita lanzar un proceso en cada llamada interna del turno, pero resigna el recordatorio de 30 minutos y el registro tardío de sesión cuando el daemon arranca después de `SessionStart`.

### D4. Shell de ejecución de los hooks (`cmd /c` en Windows, `sh -c` en Unix)

Antigravity ejecuta `command` con `cmd /c` en Windows y `sh -c` en Unix (sin campo `args`).

- **Elegido:** en Unix, reutilizar `sh_word` y `split_command` (`crates/clawg-cli/src/setup.rs:397-475`). En Windows (`Shell::Cmd`), escribir la ruta del binario tal cual si sólo tiene `[A-Za-z0-9/._-:\\]`, o entre comillas dobles `"<exe>"` si contiene espacios o metacaracteres de `cmd` (y rechazar una ruta con `"` porque no es válida en Windows ni escapable dentro de `"..."` en `cmd /c`). Como la línea siempre termina con los argumentos sin comillas (`hook <evento> --agent antigravity --client antigravity --profile P`), el último carácter nunca es `"`, así que `cmd /c` nunca quita las comillas del binario. `split_cmd` parte por espacios respetando `"..."` para reconocer hooks propios en re-corridas, conflictos y `--remove`.
- Alternativa: usar PowerShell como Cursor (`& "<exe>" ...`). Fallaría bajo `cmd /c`, que interpreta `&` como separador de comandos.

### D5. Resolución de carpeta del proyecto en `clawg hook --client antigravity`

Antigravity ejecuta el hook con su directorio de trabajo en `~/.gemini/config/`, y envía en el JSON tanto `workspacePaths` como `cwd` (el directorio de trabajo del agente).

- **Elegido:** nunca usar `std::env::current_dir()`. Si `workspacePaths` tiene más de una raíz (`len > 1`), responder `Outcome::SeveralFolders` y registrar la sesión sin proyecto (`register_without_project`), igual que Cursor (`hook.rs:660-675`), porque no hay un proyecto único sin adivinar. En otro caso (0 o 1 raíz), usar `cwd` si viene presente (leído con `folder_of`, así soporta subcarpetas declaradas en un monorepo cuando `cwd` está dentro de la única raíz) y si no viene `cwd`, la única raíz de `workspacePaths` (leída con `folder_of`). Sin ninguno, `Outcome::NoFolder`.
- Alternativa: ignorar siempre `cwd` y leer sólo `workspacePaths`. Pierde el soporte de subcarpetas declaradas cuando el agente trabaja en una subcarpeta de un repositorio.

### D6. Chequeos de Antigravity en `clawg doctor`

- **Elegido:**
  - En `hooks.runs`: pasar `installed` para Cursor y Antigravity (manteniendo `cursor_hook_installed` en `evidence` y sumando `antigravity_hook_installed` sólo cuando el hook de Antigravity está instalado, o como campo booleano si no rompe consumidores existentes; con ningún run registrado, `not_run` nombra al cliente instalado).
  - En frescura del bloque: emitir `antigravity.protocol_block` (mismo `BlockState` y reglas de `PB2`/`PB3`, con `safe_next_step` = `clawg setup antigravity --profile P`) **sólo** cuando `~/.gemini/config/GEMINI.md` tiene un bloque, un marcador suelto o es ilegible, o cuando el hook de Antigravity está instalado y hay preferencia de idioma sin bloque. Así no aparece ruido en máquinas que no usan Antigravity y los hallazgos existentes de `protocol_block` (`CLAUDE.md`) no cambian.

## Hecho

### CLI y despacho
- H1. Dado `clawg setup antigravity [--profile P] [--dry-run] [--remove] [--protocol full|short|lean|off]`, cuando se parsean argumentos, entonces MUST resolverse como `SetupClient::Antigravity` y `--protocol` MUST excluirse con `--remove`, `--local` y `--path` → `cli::tests::setup_takes_antigravity_and_its_protocol`
- H2. Dado `clawg setup antigravity` con `--local`, `--path` o `--telemetry`, cuando corre el comando, entonces MUST salir con 1 nombrando `clawg setup antigravity` sin escribir ningún archivo → `tests/binary.rs::setup_antigravity_refuses_folder_and_telemetry`
- H3. Dado `clawg hook <evento> --agent antigravity --client antigravity`, cuando se parsean argumentos, entonces MUST resolverse como `HookClient::Antigravity` → `cli::tests::hook_takes_the_client_that_runs_it`

### `clawg setup antigravity`
- H4. Dado un directorio `~/.gemini/config/` vacío y una ruta absoluta de binario, cuando se planea `clawg setup antigravity --profile P`, entonces MUST planear:
  - en `mcp_config.json`, `mcpServers.<servidor del perfil>` con `command` igual a la ruta del binario y `args` = `["mcp", "--profile", P, "--agent", "antigravity"]`;
  - en `hooks.json`, la clave `<servidor del perfil>` con `SessionStart`, `PreInvocation` y `Stop`, cada uno como lista de un objeto `{"type": "command", "command": <línea>, "timeout": 5}`;
  - en `GEMINI.md`, el bloque `lean` con marcadores y sello `<!-- clawg X.Y.Z -->` → `setup::antigravity::tests::an_empty_state_plans_the_server_the_hooks_and_the_block`
- H5. Dada una ruta de binario relativa, un JSON inválido, un archivo con forma distinta a la de Antigravity o un marcador suelto en `GEMINI.md`, cuando corre `clawg setup antigravity`, entonces MUST fallar sin escribir ningún archivo ni crear copias → `setup::antigravity::tests::a_relative_binary_path_is_refused`, `setup::antigravity::tests::an_invalid_file_writes_nothing`, `setup::antigravity::tests::a_lone_marker_writes_nothing`
- H6. Dada una ruta de binario con espacios y caracteres no ASCII, cuando se arma la línea del hook para `Shell::Posix` y `Shell::Cmd`, entonces MUST citarse correctamente para cada shell y `shell.words(line)` MUST devolver la ruta exacta y los argumentos del hook → `setup::antigravity::tests::the_hook_line_is_written_for_the_shell_that_runs_it`, `setup::antigravity::tests::a_hook_line_reads_back_as_its_words`
- H7. Dado un `mcp_config.json` con otros servidores y un `hooks.json` con otros hooks y del otro perfil, cuando corre `clawg setup antigravity` y luego `--remove`, entonces los servidores, hooks y claves ajenas MUST conservarse en su orden, una segunda corrida de instalación MUST NOT escribir nada, y `--dry-run` MUST NOT escribir nada → `setup::antigravity::tests::foreign_entries_keep_their_order`, `setup::antigravity::tests::a_second_run_changes_nothing`, `setup::antigravity::tests::dry_run_writes_nothing`, `setup::antigravity::tests::remove_after_setup_gives_back_the_files`
- H8. Dado un servidor del perfil o un hook de clawg del mismo evento y perfil con otro valor, cuando corre `clawg setup antigravity`, entonces MUST reportarse como conflicto con salida 1 sin reemplazarlo, y los otros pasos sin conflicto MUST aplicarse igual; en `--remove`, un servidor ajeno con el nombre del perfil MUST reportarse como conflicto y quedar intacto → `setup::antigravity::tests::a_different_server_is_a_conflict`, `setup::antigravity::tests::a_different_clawg_hook_is_a_conflict`, `setup::antigravity::tests::remove_leaves_a_foreign_server`
- H9. Dado `--protocol full|short|lean|off` y la preferencia de idioma del perfil, cuando corre `clawg setup antigravity`, entonces MUST escribir la variante pedida (o conservar la elegida en el sello en corridas sin `--protocol`), seguir el idioma preferido en el bloque y en el reporte, y en `--remove` conservar el bloque en `GEMINI.md` mientras el servidor del otro perfil siga en `mcp_config.json` → `setup::antigravity::tests::the_protocol_option_writes_its_variant_and_a_run_without_it_keeps_it`, `setup::antigravity::tests::remove_keeps_the_block_while_the_other_profile_is_registered`, `setup::antigravity::tests::the_report_speaks_spanish`
- H10. Dada una modificación de archivos existentes, cuando corre `apply`, entonces MUST copiar cada archivo previo a `<data>/backups/setup/<nombre>-<stamp>`, podar a 5 copias y escribir atómicamente a través de symlinks → `setup::antigravity::tests::apply_copies_the_previous_file_first`, `tests/binary.rs::setup_antigravity_installs_and_remove_undoes_it`

### `clawg hook --client antigravity` y métricas
- H11. Dada una entrada `SessionStart` de Antigravity en `camelCase` (`conversationId`, `workspacePaths`, `cwd`), cuando corre `clawg hook session-start --agent antigravity --client antigravity` en `~/.gemini/config/`, entonces MUST registrar la sesión con `conversationId` y `client = "antigravity"`, leer el proyecto desde la entrada (nunca desde `current_dir`) y escribir `{"injectSteps":[{"systemMessage":{"systemMessage":<texto>}}]}` en stdout → `hook::tests::antigravity_session_start_injects_system_message`, `tests/binary.rs::an_antigravity_session_start_reads_its_root_and_not_its_directory`
- H12. Dada una entrada `SessionStart` de Antigravity con varias raíces en `workspacePaths`, cuando corre el hook, entonces MUST NOT registrar ningún proyecto, MUST registrar la sesión sin proyecto y MUST emitir sólo las líneas de apertura (idioma / aviso de bloque) si existen → `hook::tests::antigravity_with_several_roots_registers_no_project`
- H13. Dada una entrada `SessionStart` de Antigravity con un bloque `stale` en `~/.gemini/config/GEMINI.md`, cuando corre el hook (incluso sin daemon), entonces MUST anteponer el aviso nombrando `GEMINI.md` y `clawg setup antigravity --profile P`, y MUST NOT leer `tool-failures.jsonl` → `hook::tests::antigravity_session_start_names_a_stale_protocol_block`
- H14. Dada una entrada `PreInvocation` de Antigravity (`clawg hook user-prompt-submit --client antigravity`):
  - cuando `invocationNum` es `0` o ausente y pasaron 30 minutos o más desde el más reciente entre el último save y la creación de `transcriptPath`, entonces MUST imprimir el recordatorio en `{"injectSteps":[{"systemMessage":{"systemMessage":<texto>}}]}` y registrar la sesión;
  - cuando `invocationNum > 0`, entonces MUST NOT imprimir nada, MUST NOT llamar al daemon y MUST NOT escribir en `hook-events.jsonl` → `hook::tests::antigravity_pre_invocation_runs_only_on_first_invocation`
- H15. Dada una entrada `Stop` de Antigravity (`clawg hook stop --client antigravity`):
  - cuando la sesión guardó algo sin resumen, `continuationActive` no es `true` y `terminationReason` es `"NO_TOOL_CALL"` (o ausente), entonces MUST imprimir `{"decision":"continue","reason":<pedido>}` una sola vez y dejar su línea en `hook-events.jsonl`;
  - cuando `continuationActive` es `true` o `terminationReason` es `"USER_CANCELED"` o `"ERROR"`, entonces MUST NOT imprimir nada ni preguntar al daemon → `hook::tests::antigravity_stop_asks_once_with_continue_decision`, `hook::tests::antigravity_stop_stays_quiet_when_continuing_or_canceled`
- H16. Dada la línea de `hooks.json` escrita por `clawg setup antigravity`, cuando se ejecuta a través del shell real del sistema operativo (`cmd /c` en Windows, `sh -c` en Unix) en `~/.gemini/config/` con la entrada JSON de Antigravity, entonces MUST producir la salida protojson válida y salir con 0 → `tests/binary.rs::the_installed_antigravity_hook_runs_through_a_shell`
- H17. Dada una sesión registrada con `client = "antigravity"`, cuando `clawg-core` etiqueta el cliente en `metrics::sessions`, entonces MUST conservar `"antigravity"` y MUST NOT colapsarlo a `"other"` → `metrics::sessions::tests::antigravity_is_a_known_client`

### `clawg doctor`
- H18. Dado el hook `SessionStart` de Antigravity instalado en `~/.gemini/config/hooks.json` y sin corridas en `hook-runs.jsonl`, cuando corre `clawg doctor`, entonces MUST devolver `hooks.runs` `info` `not_run` nombrando Antigravity (y sin hook de Cursor ni de Antigravity ni corridas, ningún hallazgo) → `doctor::checks::tests::an_installed_antigravity_hook_with_no_runs_is_reported`, `setup::antigravity::tests::the_session_start_hook_of_this_profile_is_found_in_hooks_json`
- H19. Dado `~/.gemini/config/GEMINI.md` con un bloque de clawg (`current`, `stale`, `newer`) o un marcador suelto, cuando corre `clawg doctor`, entonces MUST devolver `antigravity.protocol_block` con la severidad y `evidence` de `PB2`/`PB3` y `safe_next_step` `clawg setup antigravity --profile P` para `stale`; y sin bloque ni hook de Antigravity instalado, MUST NOT devolver ningún hallazgo `antigravity.protocol_block` → `doctor::checks::tests::antigravity_protocol_block_findings`, `tests/binary.rs::doctor_checks_antigravity_hook_and_protocol_block`

### Lo que no cambia
- Ningún comportamiento ni formato de `setup claude-code`, `setup claude-code --local|--path`, `setup cursor`, `hook --client claude-code` ni `hook --client cursor` cambia.
- No cambia nada fuera de `crates/clawg-core/src/metrics/sessions.rs`, `crates/clawg-cli/src/cli.rs`, `crates/clawg-cli/src/main.rs`, `crates/clawg-cli/src/setup.rs`, `crates/clawg-cli/src/setup/antigravity.rs`, `crates/clawg-cli/src/hook.rs`, `crates/clawg-cli/src/doctor/`, `crates/clawg-cli/tests/binary.rs`, `openspec/specs/{setup,hooks,doctor,metrics}/spec.md`, `docs/reference/commands.md` y `README.md`.
- No se afloja ni se borra ningún test existente.

## Datos y vuelta atrás

No toca `memory.db`, `usage.db`, `metrics.db` (esquema), identificadores guardados ni el contrato de embedding. Escribe sólo `~/.gemini/config/mcp_config.json`, `~/.gemini/config/hooks.json` y `~/.gemini/config/GEMINI.md`, copiando antes cada archivo existente a `<data>/backups/setup/`. Volver atrás es `clawg setup antigravity --remove --profile P`, o restaurar esas copias.

## Pasos

1. `metrics::sessions::tests::antigravity_is_a_known_client` → sumar `"antigravity"` a `CLIENTS` en `crates/clawg-core/src/metrics/sessions.rs` y actualizar `openspec/specs/metrics/spec.md`. Commit `feat(metrics): recognize antigravity as a session client`.
2. `cli::tests::setup_takes_antigravity_and_its_protocol`, `cli::tests::hook_takes_the_client_that_runs_it` → agregar `SetupClient::Antigravity` y `HookClient::Antigravity` en `crates/clawg-cli/src/cli.rs` y los errores `FolderForAntigravity` / `TelemetryForAntigravity` en `crates/clawg-cli/src/setup.rs`. Commit `feat(cli): accept antigravity in setup and hook`.
3. `setup::antigravity::tests::*` (H4–H10 y `the_session_start_hook_of_this_profile_is_found_in_hooks_json`) → crear `crates/clawg-cli/src/setup/antigravity.rs`, compartir los helpers de bloque/archivo/shell necesarios desde `setup.rs` sin cambiar `setup claude-code`, conectar el despacho en `crates/clawg-cli/src/main.rs` y actualizar `openspec/specs/setup/spec.md`. Commit `feat(setup): add clawg setup antigravity`.
4. `hook::tests::antigravity_*` (H11–H15) → extender `HookInput`, `envelope`, `folder`, `folder_as_sent`, `block_notice`, `ask_for_summary`, `respond_reading` y `run_of` en `crates/clawg-cli/src/hook.rs` para `HookClient::Antigravity` y actualizar `openspec/specs/hooks/spec.md`. Commit `feat(hooks): handle Antigravity lifecycle hooks`.
5. `doctor::checks::tests::an_installed_antigravity_hook_with_no_runs_is_reported`, `doctor::checks::tests::antigravity_protocol_block_findings` → sumar en `crates/clawg-cli/src/doctor/` la detección de `setup::antigravity::hook_installed` en `hooks.runs` y el chequeo `antigravity.protocol_block`, y actualizar `openspec/specs/doctor/spec.md`. Commit `feat(doctor): check Antigravity hook and protocol block`.
6. `tests/binary.rs::setup_antigravity_installs_and_remove_undoes_it`, `setup_antigravity_refuses_folder_and_telemetry`, `an_antigravity_session_start_reads_its_root_and_not_its_directory`, `the_installed_antigravity_hook_runs_through_a_shell`, `doctor_checks_antigravity_hook_and_protocol_block` → pruebas de integración de punta a punta (incluyendo ejecución del hook por `cmd /c` en Windows y `sh -c` en Unix) y documentación en `docs/reference/commands.md` y `README.md`. Commit `test(cli): cover Antigravity setup, hooks and doctor end to end`.

Después del paso 6, correr una sola vez `cargo test --workspace --target-dir target-test`, `cargo clippy --workspace --all-targets --target-dir target-test -- -D warnings` y `cargo clippy -p clawg-cli --target-dir target-test -- -D warnings`, seguido de la revisión de cambio grande (`clawg review` y `change-reviewer` en paralelo).

**Comprobación final, local (con autorización de la persona):** con el perfil `dev`, correr `clawg setup antigravity --profile dev --dry-run` y luego instalar y abrir una sesión real de Antigravity para comprobar que el servidor MCP conecta como agente `antigravity`, que `SessionStart` inyecta contexto en `hook-runs.jsonl`, que `PreInvocation` no duplica corridas en `invocationNum > 0`, que `Stop` pide resumen una vez tras guardar algo y que `--remove` devuelve `~/.gemini/config/` a su estado anterior.

## Registro

- 2026-12-18: decisiones cerradas con la persona antes de escribir el plan:
  - D1: configuración global estándar en `~/.gemini/config/mcp_config.json` y `~/.gemini/config/hooks.json`.
  - D2: escribir el bloque del protocolo en `~/.gemini/config/GEMINI.md` con `--protocol full|short|lean|off` (por defecto `lean`).
  - D3: instalar `SessionStart`, `PreInvocation` (filtrado a `invocationNum == 0` / ausente) y `Stop`.
  - D6: alcance básico en `doctor` (`hooks.runs` + frescura del bloque en `GEMINI.md`); `--local`/`--path` y `--telemetry` rechazados como en Cursor.
- 2026-12-18: plan aprobado; comienza la implementación.
- 2026-12-18: pasos 1 a 6 implementados en commits `67010a58`, `25fb2df8`, `02f31408`, `33227485`, `d6e4f693` y `e6287a5f`.
- 2026-12-18: desviación menor sobre D4 tras la ronda 1 de revisión (`ca2ce880`): en `Shell::Cmd`, cuando la ruta requiere comillas se antepone `@` (`@"<exe>"`) en lugar de `"<exe>"`, porque `cmd /c` quita la primera y última comilla cuando entre ellas hay metacaracteres como `()` o `&` (p. ej. `Program Files (x86)`). Con `@` funciona tanto bajo `cmd /c <línea>` como bajo `cmd /d /s /c "<línea>"`, y `split_cmd` tolera con y sin `@`.

## Verificación

### Comprobaciones de cierre

- `cargo test --workspace --target-dir target-test` — pasó (suite completa en verde en `e6287a5f`).
- `cargo clippy --workspace --all-targets --target-dir target-test -- -D warnings` — pasó sin avisos (`e6287a5f`).
- `cargo clippy -p clawg-cli --target-dir target-test -- -D warnings` — pasó sin avisos (`e6287a5f`).
- Tras el ajuste de revisión (`ca2ce880`): `cargo test -p clawg-cli --target-dir target-test --lib antigravity`, `cargo test -p clawg-cli --target-dir target-test --test integration antigravity` (incluyendo ejecución real por `cmd.exe /c` y `cmd.exe /d /s /c` con ruta con espacios, no ASCII, paréntesis y `&`) y `cargo clippy -p clawg-cli --all-targets --target-dir target-test -- -D warnings` — pasaron sin avisos.

### Revisión

- **Ronda 1 (`change-reviewer`, `5a676413..e6287a5f`) — `WARNINGS`:**
  - `WARNING` (`crates/clawg-cli/src/setup/antigravity.rs`): `cmd /c` quita comillas si la ruta contiene metacaracteres `&<>()@^|` (como `Program Files (x86)`). Resuelto en `ca2ce880` con el prefijo `@"<exe>"` en `cmd_word`, soporte de `@` opcional en `split_cmd` y test real en `tests/binary.rs`.
  - `SUGGESTION` (`crates/clawg-cli/src/hook.rs`): cobertura unitaria directa de precedencia de `cwd` sobre una única raíz en `workspacePaths` y fallback con `cwd` vacío. Resuelto en `ca2ce880`.
  - `SUGGESTION` (`crates/clawg-cli/src/setup/antigravity.rs`): `hooks.json` comparte prefijo de backup con Cursor (`hooks.json-<stamp>`). Mantenido tal cual para respetar H10 y AG5.
- **Ronda 2 (`change-reviewer`, `e6287a5f..ca2ce880`) — `CLEAN`:** ambos hallazgos cerrados; listo para comprobación local.

### Pendiente en local (requiere autorización de la persona)

- `clawg review` (toca el perfil local y usa el CLI de Cursor).
- Comprobación final con Antigravity real en el perfil `dev`: `clawg setup antigravity --profile dev --dry-run`, instalación, sesión real comprobando MCP con agente `antigravity`, `SessionStart` en `hook-runs.jsonl`, `PreInvocation` sin duplicados en `invocationNum > 0`, `Stop` pidiendo resumen una sola vez tras guardar y `--remove` restaurando `~/.gemini/config/`.
- Prueba en Linux (`sh -c` en `the_installed_antigravity_hook_runs_through_a_shell` en CI).
