# otel-usage — Plan

Corre en: local (el paso 0 y la comprobación final necesitan Claude Code real); los pasos 1 a 7, en cualquier máquina con el embedder falso · Necesita a la persona: para aprobar las tres decisiones y para correr el paso 0 y la comprobación final, que gastan unas pocas peticiones de su cuenta

## Problema

`clawg usage` cuenta tokens pero no dinero, y los cuenta leyendo un formato que la documentación de Claude Code llama interno.

- El uso de Claude Code sale sólo del transcript: `crates/clawg-core/src/usage/claude_code.rs:160` arma cada respuesta con `message.id` y `message.usage`. Según https://code.claude.com/docs/en/sessions, ese formato «changes between versions, so scripts that parse these files directly can break on any release».
- No hay costo en ningún lado del producto: ni `usage.db` (`SCHEMA`, `crates/clawg-core/src/usage/store.rs:554`) ni el reporte (`crates/clawg-core/src/usage/report.rs`) tienen un campo de precio. El único costo del repositorio es el de agent-eval (`crates/clawg-eval/src/bin/agent-eval/stream.rs:70`), que no mide el uso real.
- Las peticiones que Claude Code hace fuera de la conversación no están en el transcript. Según la documentación de monitoreo, `query_source` puede ser `main`, `subagent`, `auxiliary`, `plugin_model_complete` o `plugin_model_classify`; hoy el reporte no ve las `auxiliary`.

La fuente documentada existe: con `CLAUDE_CODE_ENABLE_TELEMETRY=1`, Claude Code emite por OpenTelemetry el evento `claude_code.api_request` con `model`, `cost_usd`, `cost_usd_micros`, `duration_ms`, `input_tokens`, `output_tokens`, `cache_read_tokens`, `cache_creation_tokens`, `request_id`, `query_source`, `session.id` y `event.timestamp` (https://code.claude.com/docs/en/monitoring-usage). Lo puede mandar por OTLP `http/json` a un endpoint por señal.

## Objetivo y fuera de alcance

Sirve al objetivo 1 (guardar y clasificar de forma eficiente) en su parte de medición: saber cuánto cuesta cada proyecto, cada modelo y cada día.

Entra:
- Un receptor OTLP `http/json` de logs en el daemon que guarda, de cada `api_request`, lo que el reporte usa y descarta todo lo demás al recibirlo.
- El costo en `clawg usage`, y las peticiones que el transcript no tiene.
- `clawg setup claude-code` escribe y quita las variables que lo encienden; `doctor` dice si llega.

Fuera de alcance, aunque esté cerca:
- Métricas OTLP (`claude_code.cost.usage`, `token.usage`): los eventos traen lo mismo por petición, y sumar las dos cosas contaría dos veces.
- Trazas, `tool_result` y la duración por herramienta, y la hora de fin de una sesión sin `SessionEnd`: siguen en [ideas.md](../../ideas.md) con su puerta, que este cambio destraba pero no abre.
- Protobuf, gRPC y gzip: no hay ninguna dependencia que los lea (`Cargo.lock` no tiene `prost`, `tonic` ni `flate2`), y `http/json` sin comprimir alcanza.
- Cursor: no documenta tokens ([session-tokens](../archive/2026-11-22-session-tokens/exploration.md)).
- `setup claude-code --local`: Claude Code ignora las variables del exportador en `.claude/settings.json` y `.claude/settings.local.json` de un repositorio (documentación de monitoreo).
- Precios propios: el costo es el que estima Claude Code («Cost metrics are approximations»), y el reporte lo dice.

## Decisión

### D1. Cómo se autentica el receptor

El token de la API cambia en cada arranque del daemon (`crates/clawg-cli/src/daemon/serve.rs:203`) y se borra al salir (`crates/clawg-cli/src/daemon/lifecycle.rs:166`), así que no puede ir fijo en una variable.

- **Elegido: un secreto propio del receptor**, estable, en `<data>/otlp-token` (sólo el dueño en Unix, como `token`). `setup` lo crea si falta y lo escribe en `OTEL_EXPORTER_OTLP_LOGS_HEADERS` como `Authorization=Bearer <secreto>`. Sólo abre la ruta del receptor: no da acceso a ninguna otra ruta. Otro usuario de la misma máquina llega al loopback pero no lee `~/.claude/settings.json`.
- Alternativa: la ruta sin token, sólo desde loopback (el guarda ya rechaza un `Origin` y un `Host` que no sea loopback, `crates/clawg-cli/src/daemon/guard.rs:29`). Es más simple, pero cualquier proceso local, también de otro usuario, podría escribir uso falso, y rompe la regla de que todo lo que escribe pide token (`require_bearer`, `crates/clawg-cli/src/daemon/api.rs:310`).
- Alternativa: el token de la API en la variable. No se puede, porque cambia en cada arranque.

### D2. Cómo conviven el transcript y la telemetría

Las dos fuentes ven la misma respuesta. El transcript la identifica por `message.id` (`crates/clawg-core/src/usage/claude_code.rs:175`) y la telemetría por `request_id`. Cada línea `assistant` del transcript trae también `requestId` (`req_…`), que hoy no se lee; en un transcript real de esta máquina, las 70 líneas `assistant` lo tenían.

- **Elegido: el transcript sigue siendo la fuente de las respuestas de la conversación, y la telemetría suma el costo y las peticiones que el transcript no tiene.** El lector anota el `requestId` de cada respuesta; una petición de la telemetría cuyo `request_id` coincide le pone el costo a esa respuesta, y una que no coincide (una `auxiliary`, o una que llegó con el transcript ilegible) cuenta como respuesta propia, con sus tokens. Nada se cuenta dos veces, y lo medido hasta hoy no cambia.
- Alternativa: la telemetría como fuente principal y el transcript sólo para lo que llegó con el daemon caído. Es más robusta frente al formato interno, pero cambia los números de semanas ya medidas y exige el mismo cruce por `request_id` para el respaldo.
- Alternativa: la telemetría sólo pone el costo, sin contar peticiones propias. Es la más simple, pero deja afuera justo lo que el transcript no ve.

Que `request_id` de la telemetría sea el mismo valor que `requestId` del transcript es la suposición de la que depende D2. La comprueba el paso 0, antes de escribir código. Si no coincide, el plan vuelve a la persona.

### D3. Si `setup` lo enciende siempre

- **Elegido: encendida por defecto, con `--telemetry off` para apagarla.** Como los hooks, `setup` la escribe sin que se le pida. Sólo manda datos a `127.0.0.1`, los prompts y los detalles de herramientas siguen apagados por defecto en Claude Code, y el receptor descarta todo lo que no sea el uso. Quien ya manda su telemetría a otro lado ve un conflicto y `setup` no toca esas variables (H12).
- `--telemetry on|off` sigue la forma de `--protocol` (`crates/clawg-cli/src/cli.rs:339`): sin la opción, `setup` conserva lo elegido antes, y sin elección previa la enciende. `off` quita las variables que escribió `setup` y lo anota en `<data>/preferences.json` (`usage_telemetry: false`), para que volver a correr `setup` para actualizar los hooks no la encienda de nuevo. `on` la vuelve a escribir y borra la anotación. Choca con `--remove`, `--local` y `--path`, como `--protocol`.
- Alternativa: apagada por defecto, con una opción para encenderla. Es más conservadora, pero lo que no se enciende solo no se usa, y el costo de una semana sin la opción no se recupera después.
- Alternativa: `--no-telemetry` sin recordarlo. Es más simple, pero la siguiente corrida de `setup` sin la opción la encendería sin avisar.

## Hecho

Recepción:
- H1. Dado un cuerpo OTLP `http/json` de logs con un `api_request`, cuando llega a `POST /otlp/v1/logs` con el secreto, entonces el daemon MUST guardar una fila con `request_id`, `session_id`, modelo, los cuatro tokens, `cost_usd_micros`, `query_source` y la hora del evento → `usage::otlp::tests::an_api_request_keeps_only_the_usage`, `tests/api.rs::otlp_logs_store_the_api_requests`
- H2. Dado el mismo cuerpo, entonces la fila MUST NOT guardar `user.email`, `user.account_uuid`, `user.id`, `organization.id`, el prompt ni ningún otro atributo → `usage::otlp::tests::an_api_request_keeps_only_the_usage`
- H3. Dado un registro de otro evento (`user_prompt`, `tool_result`), entonces MUST ignorarse → `usage::otlp::tests::other_events_are_ignored`
- H4. Dado un pedido sin el secreto o con otro, entonces MUST responder 401 y no guardar nada → `tests/api.rs::otlp_logs_without_the_secret_are_refused`
- H5. Dado un pedido con `Content-Type` protobuf o con `Content-Encoding` distinto de `identity`, entonces MUST responder 415 y no guardar nada → `tests/api.rs::otlp_logs_refuse_protobuf_and_compression`
- H6. Dado el mismo `request_id` recibido dos veces, entonces MUST guardarse una vez → `usage::store::tests::an_api_request_is_stored_once`

Cruce y reporte:
- H7. Dada una respuesta del transcript con `requestId` y una petición de la telemetría con ese `request_id`, cuando corre `clawg usage`, entonces MUST contarse una sola respuesta, con sus tokens del transcript y su costo de la telemetría → `usage::report::tests::a_request_seen_twice_counts_once_with_its_cost`
- H8. Dada una petición sin respuesta del transcript, entonces MUST contarse como respuesta, con sus tokens y su costo → `usage::report::tests::a_request_without_a_transcript_line_counts`
- H9. Dada una respuesta sin petición, entonces su costo MUST contarse como desconocido (`unknown_responses`), nunca como 0 → `usage::report::tests::a_response_without_a_request_has_an_unknown_cost`
- H10. La proyección por proyecto MUST usar el proyecto con que la sesión se registró en el daemon, y unir, borrar y deshacer MUST mover las peticiones como mueven las respuestas → `usage::store::tests::merge_and_undo_move_the_api_requests`

Setup y doctor:
- H11. Dado un `settings.json` sin `env`, cuando corre `clawg setup claude-code`, entonces MUST agregar `CLAUDE_CODE_ENABLE_TELEMETRY=1`, `OTEL_LOGS_EXPORTER=otlp`, `OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/json`, `OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://127.0.0.1:<puerto del perfil>/otlp/v1/logs` y `OTEL_EXPORTER_OTLP_LOGS_HEADERS` con el secreto, y MUST conservar el orden y las claves ajenas → `setup::tests::setup_turns_the_usage_telemetry_on`
- H12. Dada una de esas variables con otro valor, entonces MUST reportarse como conflicto, con salida 1, sin cambiar ninguna de las cinco → `setup::tests::a_foreign_telemetry_setting_is_a_conflict`
- H13. Cuando corre con `--remove`, entonces MUST quitar sólo las variables cuyo valor es el que escribió `setup`, y `env` si queda vacío → `setup::tests::remove_after_setup_gives_back_the_files` (ampliado)
- H14. `setup claude-code --local` y `setup cursor` MUST NOT escribir esas variables → `setup::local::tests::local_writes_no_telemetry`
- H16. Cuando corre con `--telemetry off` después de un `setup` que la encendió, entonces MUST quitar sólo las variables que escribió `setup`, sin tocar los hooks ni el servidor → `setup::tests::telemetry_off_takes_away_only_its_settings`
- H17. Dado un `--telemetry off` anterior, cuando `setup` corre sin la opción, entonces MUST NOT escribir las variables → `setup::tests::a_later_setup_keeps_the_telemetry_off`
- H18. Dado un `--telemetry off` anterior, cuando corre con `--telemetry on`, entonces MUST escribir las variables y quitar la anotación de `preferences.json` → `setup::tests::telemetry_on_turns_it_back_on`
- H19. Dado un `preferences.json` escrito por un clawg anterior, sin `usage_telemetry`, entonces MUST leerse como encendida, y uno con la clave MUST seguir leyéndose en un clawg anterior → `preferences::tests::a_file_without_the_telemetry_choice_reads_as_on`
- H15. `doctor` MUST avisar (`info`) cuando las variables faltan, y cuando están pero el daemon no tiene el puerto TCP del perfil → `doctor::checks::tests::the_usage_telemetry_is_named_when_it_cannot_arrive`

Lo que no cambia:
- Las filas de `response` y `clawg_call` y los números de `clawg usage` de una semana sin telemetría son los de hoy → los tests existentes de `usage::report`, sin cambios.
- `SCHEMA_VERSION` sigue en 1 (`crates/clawg-core/src/usage/store.rs:20`).
- No cambia nada fuera de `crates/clawg-core/src/usage/`, `crates/clawg-cli/src/daemon/`, `crates/clawg-cli/src/setup.rs`, `crates/clawg-cli/src/cli.rs` (la opción), `crates/clawg-core/src/preferences.rs` (la anotación), `crates/clawg-cli/src/doctor/`, sus tests y su documentación.
- No se afloja ni se borra ningún test existente.

## Datos y vuelta atrás

`usage.db` suma dos tablas dentro de la versión 1, como sumó `project_change` (`a_record_without_the_journal_opens_and_keeps_its_rows`, `crates/clawg-core/src/usage/store.rs`):

- `api_request(agent, request_id, at_ms, utc_offset_s, session_id, project_id NULL, machine_id, model, query_source, input, output, cache_read, cache_write, cost_usd_micros)`, clave `(agent, request_id)`, `WITHOUT ROWID`, con índice por hora y por proyecto.
- `response_request(agent, response_id, request_id)`, clave `(agent, response_id)`, con índice por `request_id`.

No se agrega ninguna columna a `response`: `import_attached` copia con `SELECT *` (`crates/clawg-core/src/usage/store.rs:532`), y una columna nueva rompería la importación de una copia anterior.

- **Ida:** `open_writable` (`store.rs:194`) crea las tablas con `CREATE TABLE IF NOT EXISTS`. Un test siembra un `usage.db` de la versión 1 sin ellas, con respuestas, llamadas y un diario de proyecto, y comprueba que abre, que conserva todo y que importa y exporta.
- **Importar una copia:** las dos tablas se copian sólo si existen en la copia; una copia anterior importa como hoy.
- **Vuelta atrás:** un clawg anterior abre el archivo (la versión sigue en 1) e ignora las tablas que no conoce. Quitar las variables con `clawg setup claude-code --remove` apaga el envío; las filas recibidas quedan, y no las lee nadie.
- **Proyectos:** `api_request` entra en `ROW_TABLES` (`store.rs:38`), así que unir, borrar y deshacer la mueven con las otras dos.

## Pasos

0. **Local, antes de código.** Con `CLAUDE_CODE_ENABLE_TELEMETRY=1` y `OTEL_LOGS_EXPORTER=console` sólo en el entorno de una corrida, `claude -p` con un pedido corto. Se comprueba: el nombre del evento y la forma de sus atributos; que `request_id` es el `requestId` de la línea del transcript; que `session.id` es el `sessionId` del transcript. Gasta una petición. Si `request_id` no coincide, D2 vuelve a la persona.
1. `a_previous_record_opens_and_keeps_its_rows` (con las tablas nuevas), `an_api_request_is_stored_once`, `merge_and_undo_move_the_api_requests` → las dos tablas, su escritura, la importación condicional y `ROW_TABLES`. Commit `feat(usage): keep api requests and the request id of each response`.
2. `a_response_keeps_its_request_id` → el lector del transcript lee `requestId` y lo escribe en `response_request` en la misma transacción que la respuesta. Commit `feat(usage): read the request id of each transcript response`.
3. `an_api_request_keeps_only_the_usage`, `other_events_are_ignored` → `usage::otlp`, una función pura del cuerpo JSON a las filas, tolerante a campos que faltan. Commit `feat(usage): read the api requests of an OTLP logs body`.
4. `otlp_logs_store_the_api_requests`, `otlp_logs_without_the_secret_are_refused`, `otlp_logs_refuse_protobuf_and_compression` → la ruta `POST /otlp/v1/logs` al lado de `/health` (`api.rs:314`), detrás del guarda de loopback, con el secreto, tope de cuerpo y el proyecto de la sesión registrada; la ruta clasificada en `PROJECT_INPUTS` (`tests/api.rs`). `docs/reference/daemon.md` y `specs/usage`. Commit `feat(daemon): receive Claude Code's api requests over OTLP`.
5. `a_request_seen_twice_counts_once_with_its_cost`, `a_request_without_a_transcript_line_counts`, `a_response_without_a_request_has_an_unknown_cost` → `cost_usd` en cada grupo y en el total de `clawg usage`, con `unknown_responses`. `docs/reference/commands.md` y `specs/usage` (U8). Commit `feat(usage): report the estimated cost`.
6. `setup_turns_the_usage_telemetry_on`, `a_foreign_telemetry_setting_is_a_conflict`, `remove_after_setup_gives_back_the_files`, `local_writes_no_telemetry`, `telemetry_off_takes_away_only_its_settings`, `a_later_setup_keeps_the_telemetry_off`, `telemetry_on_turns_it_back_on`, `a_file_without_the_telemetry_choice_reads_as_on` → la opción `--telemetry`, la anotación en `preferences.json`, el paso de `env` en el mismo archivo que los hooks (`plan_hooks`, `crates/clawg-cli/src/setup.rs:290`), su línea del reporte en los dos idiomas y el secreto. `specs/setup`, README y `commands.md`. Commit `feat(setup): turn Claude Code's usage telemetry on`.
7. `the_usage_telemetry_is_named_when_it_cannot_arrive` → el chequeo al lado de `stop_hook` (`crates/clawg-cli/src/doctor/checks.rs:1302`). `specs/doctor`. Commit `feat(doctor): say when the usage telemetry cannot arrive`.

Después del paso 7, la suite y los dos clippy, una vez.

**Comprobación final, local, con el perfil `dev`:** `clawg setup claude-code --profile dev` con el binario de debug escribe las variables en la configuración de usuario de Claude Code; una sesión corta; `clawg usage --by session --profile dev` muestra el costo, y la cantidad de respuestas coincide con la de antes de encender la telemetría más las `auxiliary`. Después, `--remove` deja la configuración como estaba. Toca `~/.claude/settings.json`, así que necesita la autorización de la persona.

## Registro

- 2026-12-09: la persona aprobó el plan con D1 y D2 como estaban y D3 cambiada: «Deberia de activarse siempre puedes agregar un flag para desactivarla pero por defecto que se active». La forma `--telemetry on|off`, recordada en `preferences.json`, se eligió para que una corrida posterior de `setup` no la vuelva a encender (H16 a H19).
- 2026-12-09, paso 0, con Claude Code 2.1.341 y una petición `claude -p` sin la configuración de usuario (`--setting-sources project --strict-mcp-config`, para que no corrieran los hooks de prod), enviada por OTLP `http/json` a un receptor de prueba en loopback. D2 se sostiene: el `request_id` del `api_request` es el `requestId` de la línea `assistant` del transcript, `session.id` es su `sessionId` y los tokens coinciden (`cache_read_tokens` 28971 en los dos). Lo que el plan no decía y la implementación tiene en cuenta:
  - `OTEL_LOGS_EXPORTER=console` no imprimió nada en una corrida `-p`; el exportador OTLP sí entregó.
  - El cuerpo llega con `Content-Type: application/json`, sin `Content-Encoding`, con el encabezado `Authorization` de `OTEL_EXPORTER_OTLP_LOGS_HEADERS`, en varios POST por sesión.
  - El evento se reconoce por el cuerpo del registro (`claude_code.api_request`) y por el atributo `event.name` (`api_request`). Los demás eventos de la misma sesión (`managed_settings_resolved`, `plugin_loaded`, `user_prompt`, `assistant_response`) se ignoran.
  - `query_source` vino como `sdk`, un valor que la documentación no lista: se guarda el texto que llegue, sin una lista cerrada.
  - Los enteros llegaron como números JSON; la especificación de OTLP/JSON los codifica como texto, así que el lector acepta las dos formas.
  - Los atributos de cuenta (`user.email`, `user.account_uuid`, `user.account_id`, `user.id`, `organization.id`) y `anthropic.plan` vienen en cada registro: H2 los descarta.

- Paso 4: el secreto se lee de `<data>/otlp-token` en cada pedido, no al arrancar, para que el `setup` que lo crea con el daemon ya corriendo no pida reiniciarlo; no suma ningún campo a `AppCtx`. La ruta responde 200 `{}` también con el registro apagado (`CLAWG_METRICS=off`), para que Claude Code no reintente.
- Paso 5, desvío: el reporte da el costo como `cost_usd_micros` (entero, con `sum` y `unknown_responses`, como los tokens) en lugar de `cost_usd` con decimales, para sumar sin redondeos y mantener `Sums` con `Eq`. `clawg usage` lee las peticiones y sus enlaces desde una hora antes de la ventana (`REQUEST_MARGIN_MS`), porque una petición y su respuesta caen a segundos y pueden quedar a los dos lados del corte; una petición sin respuesta sólo cuenta si cae dentro. Una petición sin proyecto toma el de una respuesta de su sesión: el daemon olvida la sesión al recibir `SessionEnd`, y los últimos eventos pueden llegar después. `clawg usage` abre `usage.db` en sólo lectura, así que lee sin las tablas nuevas un registro anterior a ellas (`a_previous_record_reads_without_api_requests`).

- Paso 6, desvío de H19: la elección `--telemetry off` no va en `preferences.json` sino en `<data>/usage-telemetry-off`, un archivo cuya presencia la dice. `preferences.json` se lee con `deny_unknown_fields` (`OnDisk`, `crates/clawg-core/src/preferences.rs`), así que un clawg anterior que encontrara `usage_telemetry` rechazaría el archivo entero y perdería también el idioma; `review.json` ya vive aparte por lo mismo. El test de H19 queda como `the_telemetry_choice_is_kept_apart_from_the_preferences`.
- Paso 6, lo que el plan no decía: las variables son del perfil cuando el endpoint es el de su daemon; si apunta al daemon del otro perfil se dejan sin conflicto (`OtherProfile`), para que `setup --profile dev` no salga con 1 en una máquina donde prod ya la encendió. Un `OTEL_EXPORTER_OTLP_ENDPOINT` del usuario también es conflicto, porque dice que manda su telemetría a otro lado. Si `otlp-token` se perdió y las variables del perfil siguen, el secreto se toma de `OTEL_EXPORTER_OTLP_LOGS_HEADERS` y se vuelve a escribir. Comprobado con otra petición `claude -p` contra un receptor de prueba: el encabezado llega como `Authorization: Bearer <secreto>`, y sin `OTEL_METRICS_EXPORTER` no sale nada hacia el puerto OTLP por defecto (4318).
- Paso 6: tres tests existentes de `setup.rs` (`an_empty_state_plans_the_server_the_hooks_and_the_block`, `an_old_shell_hook_of_clawg_is_migrated_in_place`, `foreign_hooks_and_keys_keep_their_order`) comparan el `settings.json` entero; ahora esperan también `env`, sin quitarles ninguna comprobación.

- Cierre: `agent-eval` arma un `setup::State` en dos lugares de `crates/clawg-eval/src/bin/agent-eval/arm.rs`; sus brazos quedan con la telemetría apagada (`off_before: true`), porque miden la memoria y su telemetría iría al puerto del perfil y no al del brazo. Fuera de la lista de "No cambia" también cambiaron `crates/clawg-core/src/paths.rs` (los dos archivos de datos), `crates/clawg-cli/src/usage.rs` (el reporte y `api_requests` en `usage import`) y `crates/clawg-cli/src/main.rs` (la opción y su rechazo en cursor): todo es el cableado de los pasos, sin cambiar lo de antes.

## Verificación

Comprobaciones de cierre sobre 8b2fe887, con salida 0: `cargo test --workspace --target-dir target-test`, `cargo clippy --workspace --all-targets --target-dir target-test -- -D warnings` y `cargo clippy -p clawg-cli --target-dir target-test -- -D warnings`. La primera corrida falló: 90af45cd no compilaba `agent-eval` (le faltaba el campo nuevo de `State` en dos lugares) y clippy marcaba `type_complexity` en `hooks_in` y `cloned_ref_to_slice_refs` en un test; se arregló en ed307ede y 8b2fe887.

Ronda 1 de revisión, en paralelo: `clawg review` (grok-4.7-high, sesión f640982a-2e49-4f7e-afdb-f08061d0864e) y `change-reviewer`. Los dos terminaron con WARNINGS y los dos lo mergearían.

- Espacios de más en los cuatro mensajes de `usage_telemetry` de `doctor` (los dos revisores): una continuación `\` perdida al escribir el texto. Arreglado en b164246b, con una aserción de un solo espacio en los dos idiomas.
- `--telemetry off` con el endpoint del otro perfil no se recordaba (`clawg review`): el retorno temprano dejaba `remember_off` en `None`. Arreglado en efb20a86 (`telemetry_off_is_remembered_while_the_other_profile_has_it`).
- `--remove` y `--telemetry off` borraban un `CLAUDE_CODE_ENABLE_TELEMETRY=1` que el usuario ya tenía para su propia telemetría (`change-reviewer`). Arreglado en efb20a86: esa llave se deja cuando `env` tiene otra variable `OTEL_` que no es de setup (`a_switch_the_user_had_stays_after_a_remove`).
- Sin test de que `setup cursor --telemetry` salga con 1 (`change-reviewer`, sugerencia). Sumado en 1d337342 (`setup_cursor_refuses_the_telemetry`).
- 90af45cd y ef690d52 no compilan `agent-eval` solos (`change-reviewer`): arreglarlo pide reescribir el historial de develop, y eso queda para la persona.
- Archivos fuera de la lista (los dos revisores): anotados arriba en el Registro.
- Sin cambio, con su motivo:
  - `doctor` mira sólo el endpoint, no las otras cuatro variables: setup las escribe juntas, y un archivo con el endpoint del perfil y sin las demás ya es una edición a mano.
  - Un `model` con `/` (un ARN de Bedrock) se descarta, igual que lo descarta el lector del transcript (`plain_id`).
  - Una petición `subagent` sin línea del transcript no suma a `subagent_responses`: el evento no dice de qué subagente es.

Comprobaciones de cierre sobre 1d337342, con salida 0: las mismas tres.

Ronda 2, sólo 8b2fe887..1d337342: `clawg review` (sesión a84b288b-d4c9-4d00-8b79-5bb3da9a8693) CLEAN; `change-reviewer` WARNINGS, con W1, W2, W4 y S1 resueltos y abierto sólo W3, el historial. Su sugerencia nueva (la llave se deja o se quita según una sola señal, otra variable `OTEL_` en `env`) queda sin cambio: el caso que deja la llave de más no exporta nada sin un exportador, y el que la quita de más necesita que el usuario no tenga ninguna `OTEL_` en `settings.json`; la spec lo dice tal cual.

W3 queda como está, sin reescribir el historial: lo que cuenta es que el último commit compile y pase la suite, y lo hace; `90af45cd` y `ef690d52` no compilan `agent-eval` sueltos.

Comprobación final en local, con el perfil `dev` y el binario de 1d337342, autorizada por la persona:

- `setup claude-code --profile dev --dry-run` sobre la configuración real también registraba `clawg-dev`, sumaba seis hooks y reescribía el bloque de `CLAUDE.md`, y un `--remove` posterior se llevaba ese bloque, que es el mismo de prod. Así que `setup` corrió con `CLAUDE_CONFIG_DIR` en una copia de `settings.json` y `CLAUDE.md`, y escribió las cinco variables (el endpoint `http://127.0.0.1:27381/otlp/v1/logs`) y `<data>/otlp-token`. Sólo esas cinco variables pasaron al `settings.json` real, guardado antes byte a byte.
- Con el daemon de `dev` arriba, la ruta respondió 401 a un pedido sin el secreto, y `doctor --profile dev` no avisó de la telemetría.
- Una sesión de `claude -p` con Haiku, sin hooks ni servidores MCP, informó `total_cost_usd` 0,0039139. El daemon guardó una sola fila en `api_request`, con la misma sesión, `query_source` `sdk` y 3914 millonésimas.
- `clawg usage --profile dev --by session --since 1h` mostró esa sesión con una respuesta, sus tokens y `cost_usd_micros` 3914 con `unknown_responses` 0: la línea del transcript y la petición se contaron una vez.
- El log del daemon, sin errores ni avisos. Después: `settings.json` devuelto desde la copia e idéntico a ella (`cmp`), el daemon detenido con `clawg stop --profile dev`, y borrados el transcript de prueba y las dos copias que `setup` dejó en `<data>/backups/setup/`. `otlp-token` queda en `~/.clawg-dev`.

Queda, después de publicar, correr `clawg setup claude-code` en prod y mirar unos días de `clawg usage` con costo.
