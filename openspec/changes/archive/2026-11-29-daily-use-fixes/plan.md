# daily-use-fixes — Plan

Corre en: local · Necesita a la persona: para aprobar el plan, y después de publicar, para correr `clawg setup` otra vez y para la prueba a mano de Cursor y Claude Code en un mismo proyecto

## Problema

La primera semana de la meta de la etapa ([ROADMAP.md](../../../ROADMAP.md), «La meta de esta etapa») se midió en prod el 2026-11-29, en sólo lectura sobre `metrics.db`, `memory.db` y `hook-runs.jsonl`:

1. **El resumen de la sesión anterior se recorta al arrancar.** Con 0.94.2 (2026-11-24 a 11-26), 36 de 36 contextos de arranque lo trajeron entero; con 0.96.0 (11-26 a 11-29), 45 de 59 (76 %; la meta pide 95). Entre 0.94.2 y 0.96.0 ningún commit tocó el armado del contexto: lo que cambió es el tamaño de los `session_summary`, con una mediana de 2,7 KB hasta el 11-25 y de 4,2 a 5,6 KB desde el 11-26.
   - El arranque pide el contexto con `SESSION_BUDGET`, que es el mismo `DEFAULT_BUDGET` de 8.000 bytes de `recall_context` (`crates/clawg-cli/src/hook.rs:95`, `crates/clawg-core/src/memory/retrieval/prompt_builder.rs:62`), menos lo que ocupan las reglas (`context_budget`, `hook.rs:205-207`).
   - El tope de 10.000 bytes es lo que el cliente inyecta: más allá, Claude Code pasa la salida a un archivo y el agente ve un fragmento (`prompt_builder.rs:59-61`, `openspec/changes/archive/2026-10-17-context-budget/exploration.md:45`). Lo fija `what_the_hook_adds_stays_small` (`hook.rs:2322-2347`) con el peor caso de cada línea que el hook suma.
   - Lo que el hook suma se reserva entero aunque casi nunca aparezca: el aviso de compactación (`hook.rs:244-260`), el del modelo que no cargó (`:261-281`), los de síntesis, revisión y sugerencias (`:282-284`) y el del bloque viejo. En el peor caso eso son unos 1.830 bytes. En el caso común, sólo la línea del idioma y el encabezado, unos 275.
   - Cuando no entra, `fit_to_budget` corta el resumen desde el final (`prompt_builder.rs:523-526`, `shorten` en `:628-639`), que es donde están Próximos pasos, Archivos relevantes y Validación.
   - Ningún texto que lee el agente le pone un largo al resumen: ni el pedido de `stop` (`crates/clawg-cli/src/summary_request.md:1`, `summary_request.es.md:1`) ni la sección del protocolo (`crates/clawg-cli/src/mcp/protocol.md:128-145`, `protocol.es.md:132-147`, `protocol.lean.md:52-69`, `protocol.lean.es.md:58-75`).
2. **`doctor` avisa de versiones vivas que no existen.** Da 8 `warn` `memory.topic` `several_live_saves`. En los 8 casos, el save nuevo bajo la misma clave reutiliza las filas de los pedazos que no cambiaron. Por ejemplo, los saves 5807 y 5808 comparten las filas 114900 a 114904 y 114906, y la revisión reemplazó las demás. `topic_versions` agrupa cada fila con `MIN(save_id)` (`crates/clawg-core/src/memory/projects/inspect.rs:481`), o sea con el save viejo, y cuenta dos.
3. **Cursor con varias carpetas no cuenta sus sesiones.** Cursor guardó en 5 proyectos desde el 11-24, pero `metrics sessions` registra 4 sesiones suyas, todas de fluvel. Las conversaciones con varias raíces (las 4 que hubo traían 9) salen por `missing_folder` (`hook.rs:593-598`, llamado en `:751-753`) antes de registrar la sesión (`:770-774`), como pide CU7 (`openspec/specs/hooks/spec.md:174`). Sin sesión, el daemon descarta sus llamadas (`count_tool_call`, `crates/clawg-cli/src/daemon/api/sessions.rs:178-185`), y cada save se sella con la sesión de su agente y su proyecto (`crates/clawg-cli/src/daemon/api/memories.rs:863`), que no existe.
4. **Sólo se registra el arranque.** `hook-runs.jsonl` guarda un renglón sólo para `session-start` (`hook.rs:558`). `Run` no tiene evento (`crates/clawg-cli/src/hook_log.rs:62-78`), y HR1, SU9 y SS1 piden que los otros hooks no dejen renglón (`openspec/specs/hooks/spec.md:199`, `:299`, `:305`). Así no se ve cuánto tardan `user-prompt-submit`, `stop` ni `session-end`. Tampoco queda escrito cuántas veces `stop` pidió el resumen: no hay un `CountKind` para eso (`crates/clawg-core/src/metrics/sessions.rs:93-108`).
5. **El reporte de sesiones mezcla las revisiones.** `clawg review` registra su sesión con el agente `cursor-review` (`crates/clawg-cli/src/review.rs:35`, `:572`), y `--by day` y `--by project` la suman con las de trabajo (`crates/clawg-core/src/metrics/session_report.rs:184-188`). Sólo `--by agent` las separa.
6. **El brazo B de ram-footprint-gates sigue sin decidir** (`openspec/changes/archive/2026-10-29-ram-footprint-gates/state.yaml:18`, `ROADMAP.md:44`). Su umbral es «más de la mitad de las cargas de un día son un `wake` que nadie usó» (`ram-footprint-gates/exploration.md:173`). Medido por día del 21 al 29-11, el máximo fue 48 % (25-11), y en la semana 49 de 139 cargas (35 %).

## Objetivo y fuera de alcance

Sirve al objetivo 1 (que el traspaso entre sesiones llegue entero) y a la meta de la etapa: medir bien las dos semanas de uso diario.

Cambia:
- el presupuesto del arranque, que deja de reservar líneas que no se imprimen;
- un largo pedido al resumen de sesión;
- el conteo de `doctor`;
- el registro de una sesión de Cursor con varias carpetas;
- el renglón de los otros hooks y el conteo del pedido de resumen;
- el reporte de sesiones sin las revisiones;
- el cierre escrito del brazo B.

Fuera de alcance:
- El orden en que `fit_to_budget` corta, y un recorte que conserve las últimas secciones del resumen. Se abre sólo si, con este cambio publicado, el resumen sigue llegando recortado en más de 5 de cada 100 arranques.
- El default de `recall_context`, que sigue en 8.000 (`crates/clawg-cli/src/daemon/api/memories.rs:164`).
- Darle contexto a una conversación de Cursor con varias carpetas (ver Decisión).
- El `wake` y `CLAWG_EMBEDDER_IDLE_MINUTES`.
- `memory.db`: ningún paso cambia su esquema ni sus datos.

## Hecho

Presupuesto del arranque (`crates/clawg-cli/src/hook.rs`):
- H1. Dado el peor caso de cada línea que el hook suma (el de `what_the_hook_adds_stays_small`), cuando se arma el arranque, entonces el texto entero MUST ocupar como mucho 10.000 bytes en español y en inglés → `hook::tests::what_the_hook_adds_stays_small`, reescrito para medir el total y no `context_budget + with`.
- H2. Dado un arranque que sólo suma la línea del idioma, entonces el contexto MUST pedirse con al menos 8.600 bytes → `hook::tests::a_start_with_only_the_language_line_asks_for_more_context` (era 8.800; corregido con aprobación el 2026-11-29, ver Registro)
- H3. Dado un arranque con aviso de compactación, bloque viejo o reglas, entonces el contexto MUST pedirse con lo que esas líneas dejan, sin bajar del caso de H1 → `hook::tests::what_the_hook_knows_it_prints_comes_out_of_the_context`
- H4. Dadas más de 2 sugerencias de proyecto, entonces el arranque MUST nombrar 2 y decir cuántas más hay, y una cuyo nombre e id pasan de 128 bytes MUST contarse sin nombrarse → `a_project_too_long_to_name_is_counted_with_the_rest` (`crates/clawg-cli/src/mcp/tools.rs`) (era 3; corregido con aprobación el 2026-11-29)
- H4b. Dada una causa del modelo de cualquier largo, entonces el arranque MUST repetir como mucho 200 bytes de ella, cortados en el borde de un carácter → `hook::tests::a_cause_is_cut_at_a_characters_edge` y `the_late_lines_fit_their_reserve`
- H5. `recall_context` sin presupuesto MUST seguir pidiendo 8.000 → el test que ya lo fija en `daemon/api/memories.rs`, sin tocarlo.

Largo del resumen:
- H6. El pedido de `stop`, en español y en inglés, MUST decir que el resumen ocupa como mucho 2.500 caracteres → `hook::tests::the_summary_request_gives_the_summary_a_length`
- H7. La sección «Resumen de sesión» del protocolo, en `full` y `lean` y en los dos idiomas, MUST decir el mismo largo, y las siete secciones MUST seguir siendo siete → `mcp::protocol::tests::the_summary_section_gives_the_summary_a_length`, más los tests que ya cuentan las secciones (`hook.rs:1194`, `mcp/server.rs:3131`, `:3144`) sin tocarlos.

`doctor` (`crates/clawg-core/src/memory/projects/inspect.rs`):
- H8. Dados dos saves bajo una clave donde el nuevo reutiliza pedazos del viejo y la revisión reemplazó los demás, entonces `topic_versions` MUST contar un save → `inspect::tests::a_piece_a_newer_save_reuses_counts_with_the_newer`
- H9. Dados dos saves vivos sin pedazos compartidos, entonces MUST seguir contando dos → `two_live_saves_of_one_topic_are_found` y `the_pieces_of_one_save_are_one_version`, sin tocarlos.

Cursor con varias carpetas:
- H10. Dada una conversación de Cursor con dos raíces o más, cuando corre `session-start`, entonces el hook MUST registrar la sesión sin proyecto y MUST seguir imprimiendo sólo la línea del idioma → `a_cursor_session_with_two_roots_registers_a_session_without_a_project` (`crates/clawg-cli/tests/binary.rs`), que reemplaza a `a_cursor_session_with_two_roots_registers_no_project` (`binary.rs:2551`), porque CU7 cambia.
- H11. Dada esa sesión, cuando el puente avisa una llamada sin proyecto, entonces MUST contarse en ella → `daemon::api::sessions::tests::a_call_without_a_project_counts_in_the_session_without_one`
- H12. Dada esa sesión y ninguna del mismo agente en el proyecto del save, cuando llega el save, entonces MUST sellarse con la sesión sin proyecto → `a_save_with_no_session_in_its_project_falls_to_the_session_without_one` (`crates/clawg-cli/tests/api.rs`)
- H13. Dada una sesión del agente en el proyecto del save, entonces el save MUST sellarse con ella y no con la que no tiene proyecto → el mismo test, segundo caso.

Registro de los otros hooks (`crates/clawg-cli/src/hook_log.rs`, `hook.rs`):
- H14. Dado un renglón sin `event`, de una versión anterior, entonces MUST leerse como `session_start` → `hook_log::tests::a_line_without_an_event_is_a_session_start`
- H15. Dados `user-prompt-submit`, `stop` y `session-end`, cuando corren, entonces cada uno MUST dejar un renglón con su evento, su resultado y su duración, y ningún valor de la entrada → `hook::tests::every_hook_but_the_tool_ones_leaves_its_line`
- H16. Dado un `stop` que pide el resumen, entonces su resultado MUST ser `summary_asked`; uno que no lo pide, `summary_not_due` → `hook::tests::a_stop_names_whether_it_asked`
- H17. Dados `post-tool-use` y `post-tool-use-failure`, entonces MUST NOT dejar renglón → el test de `binary.rs:2274`, sin tocarlo.
- H18. `doctor` MUST listar sólo los inicios de sesión, como hoy, y MUST sumar en la evidencia cuántos renglones hay por evento y resultado → `doctor::checks::tests::the_hook_runs_count_each_event_and_list_only_the_starts`

Conteo del pedido y reporte:
- H19. Dada una sesión a la que `POST /v1/sessions/summary` le dice que sí, entonces MUST sumar `summary_asked` en `session_count`; un no MUST NOT sumar → `daemon::api::sessions::tests::a_summary_asked_for_is_counted_once`
- H20. Dado un `metrics.db` con filas de `summary_asked`, entonces `clawg metrics sessions` MUST mostrar `summary_asked` por grupo → `session_report::tests::a_report_counts_the_summaries_asked_for`
- H21. Dadas sesiones de `cursor-review` y de trabajo, cuando corre `metrics sessions` sin `--with-reviews`, entonces las de revisión MUST NOT sumarse; con la opción, MUST sumarse → `metrics::tests::the_sessions_report_leaves_out_the_reviews_unless_asked`

Sin cambiar:
- Nada fuera de `crates/clawg-cli/src/{hook.rs,hook_log.rs,summary_request*.md,mcp/protocol*.md,doctor/,daemon/api/sessions.rs,daemon/api/memories.rs,daemon/sessions.rs,metrics.rs,cli.rs}`, `crates/clawg-core/src/metrics/` y `crates/clawg-core/src/memory/projects/inspect.rs`, sus tests, las specs y la documentación.
- No se afloja ni se borra ningún test existente. Las excepciones son los que fijan lo que este cambio cambia a propósito: `what_the_hook_adds_stays_small`, que se reescribe para medir el total; `a_cursor_session_with_two_roots_registers_no_project`, que se reemplaza por H10; y los que piden que `user-prompt-submit` no deje renglón (`a_prompt_records_nothing_and_keeps_the_whole_deadline`, `hook.rs:1612`; `user_prompt_submit_leaves_no_run`, `:1930`), que pasan a pedir su renglón. Cada uno queda anotado en Registro.
- El contrato del agente (`agent_contract.json`, `agent_contract.es.json`) no cambia.

## Medición

- **Métrica:** la parte de los contextos de arranque sin `context.cut` `block=last_session` (`gauge_minute` de `metrics.db`), y la mediana del tamaño de los `session_summary`.
- **Línea base:** 45 de 59 (76 %) con 0.96.0, y una mediana de 4,2 a 5,6 KB por día desde el 2026-11-26.
- **Umbral, fijado antes de medir:** 95 de cada 100 arranques con el resumen entero, en los tres días siguientes a publicar y a correr `clawg setup` otra vez. Si no llega, se abre el recorte que conserva las últimas secciones (fuera de alcance arriba).

## Decisión

**Presupuesto.** Elegido: pedir el contexto con lo que queda de 10.000 después de lo que el hook ya sabe que imprime (encabezado, idioma, reglas, bloque viejo, compactación), menos una reserva fija para las líneas que llegan con la respuesta (modelo que no cargó, síntesis, revisión y como mucho 3 sugerencias), y separar `SESSION_BUDGET` de `DEFAULT_BUDGET`. En el caso común da unos 8.480 bytes en lugar de 8.000. Alternativas:
- Subir `SESSION_BUDGET` fijo: con el peor caso de hoy el margen es de unos 170 bytes, y H1 falla con más.
- Subir `DEFAULT_BUDGET`: mueve también el default de `recall_context`, que el golden mide en 8.000 (`openspec/config.yaml`, «recall_context takes a byte budget»).

**Largo del resumen.** Elegido: 2.500 caracteres, que entran con las preferencias de un proyecto grande en unos 9.000 bytes. Alternativas:
- Un tope en `save_memory`: rechaza un save que la persona quiere guardar.
- Un número de líneas: depende de su ancho y no se compara con el presupuesto.

**Cursor con varias carpetas.** Elegido: registrar la sesión sin proyecto, para contarla, y seguir sin contexto. Alternativas:
- Un contexto por raíz con el presupuesto repartido: con 9 raíces da unos 1.000 bytes por proyecto y las preferencias se repiten 9 veces.
- Un contexto sobre el grupo de proyectos (un `project_ids` en `/v1/context`, que hoy toma uno solo, `memories.rs:245-261`): es un cambio de recuperación con su propio golden, y se abre aparte si el conteo muestra que esas sesiones pesan.

**Brazo B.** Elegido: cerrarlo sin cambio por su umbral, con la medición escrita. Alternativa: B1, `wake: false` en `user-prompt-submit` (un campo nuevo en `RegisterRequest`, `crates/clawg-cli/src/daemon/api/projects.rs:25-44`). Ahorra unas 6 cargas por día, y a cambio la primera búsqueda después de 10 minutos quietos paga de 0,5 a 2 s.

**Reviews fuera del reporte.** Elegido: dejar afuera, por omisión, las sesiones del agente de `clawg review` (`DEFAULT_AGENT`, de `crates/clawg-cli/src/review.rs`), con `--with-reviews` para sumarlas. Alternativas:
- Reconocerlas por tener modelo o veredicto: una revisión que murió antes de cerrar no tiene ninguno.
- Reconocerlas por cliente: las de Cursor de trabajo también son `cursor`.

Límite conocido: una revisión corrida con otro `--agent` se suma.

## Datos y vuelta atrás

`memory.db` no cambia de esquema, y un save sólo puede quedar con otro `source_session_id` cuando su agente no tiene sesión en su proyecto y sí una sin proyecto (paso 7), que ahora se olvida al cerrar. `metrics.db` gana un tipo de conteo, `summary_asked`, en `session_count.kind`, sin cambiar el esquema: una versión anterior lo saltea al leer (`a_count_of_a_kind_this_clawg_does_not_know_is_skipped`, `crates/clawg-core/src/metrics/store.rs`), y lo pierde de una fila que reescribe. Los renglones de `user-prompt-submit`, `stop` y `session-end` van a `hook-events.jsonl`, que una versión anterior no lee, así su `doctor` sigue listando sólo los inicios de `hook-runs.jsonl`. Para volver atrás se instala la versión anterior; ningún archivo hay que tocar a mano.

## Pasos

1. `a_piece_a_newer_save_reuses_counts_with_the_newer` → `topic_versions` agrupa cada fila con el save más nuevo que la contiene y cuyo primer pedazo está vivo. Spec `doctor` R6, fila 1. `fix(doctor): count a piece two saves share with the newer one`
2. H2, H3, H4 y H1 reescrito → presupuesto del arranque desde lo que el hook imprime, `SESSION_BUDGET` propio, 3 sugerencias como mucho. Spec `hooks` (`:63`, `:139`). `feat(hook): give the session context the room the hook leaves`
3. H6 y H7 → el largo en `summary_request*.md` y en la sección de los cuatro `protocol*.md`. Spec `hooks` SS1 y la sección del protocolo en `specs/mcp`. `feat(protocol): ask for session summaries of at most 2,500 characters`
4. H14 a H18 → `event` en `Run`, renglón de `user-prompt-submit`, `stop` y `session-end`, con una reserva para escribirlo dentro de su plazo, y `doctor` que cuenta por evento. Specs `hooks` (la definición de corrida en `:26`, HR1, SU9, SS1) y `doctor` HR6. `feat(hook): record every hook run with its event`
5. Antes, un test que lea con la versión de hoy un `kind` desconocido. Después, H19 y H20 → `CountKind::SummaryAsked`, sumado por `summary` (`daemon/api/sessions.rs:169`), y en el reporte. Spec `metrics` SU1 y SU11. `feat(metrics): count the session summaries a stop asks for`
6. H21 → `--with-reviews` en `metrics sessions`. Spec `metrics` SU11 y SU13, y `docs/reference/commands.md`. `feat(metrics): leave review sessions out of the sessions report`
7. H10 a H13 → `session-start` de Cursor con varias raíces registra la sesión sin proyecto, y un save sin sesión en su proyecto cae en la del agente sin proyecto. Specs `hooks` CU7 y `metrics` SU8. `feat(hook): count a Cursor session with several folders`
8. Sin test: el brazo B se cierra con la medición en `ram-footprint-gates/state.yaml`, `ROADMAP.md:44` e `ideas.md:76`. `docs(openspec): close the wake arm by its gate`

Después: la suite entera y los dos clippy sobre el último commit, la revisión de `clawg review` y `change-reviewer` en paralelo, `Verificación`, el archivo y el minor siguiente.

## Registro

- 2026-11-29: plan escrito desde cuatro exploraciones de sólo lectura y la medición en prod.
- 2026-11-29: plan aprobado. Cursor con varias carpetas se cuenta, sin contexto, y el brazo B se cierra sin cambios por su umbral.
- Paso 2, desvíos:
  - La reserva medida para las líneas tardías es de 1.241 bytes en el peor caso, no de unos 1.000 (`the_late_lines_fit_their_reserve`). Queda en 1.250 (`LATE_LINES`). Con sólo la línea del idioma el contexto se pide con unos 8.480 bytes en lugar de 8.000, así que H2 pide 8.450 y no 8.800.
  - H4 ya se cumplía: `suggestion_note` nombra dos sugerencias y cuenta el resto (`NOTED_SUGGESTIONS`, `crates/clawg-cli/src/mcp/tools.rs:854`), así que no hubo nada que cambiar.
  - Se sumó un corte de la causa del modelo a 200 bytes (`CAUSE_BYTES`): sin él, la reserva no tenía tope.
  - `the_rules_come_out_of_the_context_budget` se reescribió para la firma nueva de `context_budget` y conserva lo que afirma: lo que pierde el contexto es lo que ocupan las reglas.
- Paso 3: el largo va en la frase que abre la sección y no en un punto nuevo, así las siete secciones siguen siendo siete. La frase de LAST SESSION suma que un resumen más largo llega recortado. El contrato del agente no cambió.
- Paso 4, tests que cambian a propósito:
  - `a_prompt_records_nothing_and_keeps_the_whole_deadline` pasa a `a_prompt_out_of_time_still_leaves_its_line_by_the_deadline`.
  - `user_prompt_submit_leaves_no_run` pasa a `every_hook_but_the_tool_ones_leaves_its_line`.
  - `a_session_end_closes_the_session_and_prints_nothing` pedía que el fin no dejara líneas, y ahora pide las tres que deja.
  - `a_run_is_one_json_line_with_every_field` suma el campo `event`.
  - `stop` de Cursor no deja línea, porque `clawg setup cursor` no lo instala; `user-prompt-submit` de Cursor tampoco, como antes.
  - Un `doctor` de una versión anterior ignora el campo `event` y lista las líneas de los otros hooks como inicios. Pasa sólo después de volver a una versión anterior, y no cambia ningún código de salida.
- Paso 5: el test que lee un `kind` desconocido ya existía (`a_count_of_a_kind_this_clawg_does_not_know_is_skipped`, `crates/clawg-core/src/metrics/store.rs`), así que no se escribió otro. H19 quedó en `crates/clawg-cli/tests/api.rs` y no en `daemon::api::sessions::tests`, donde están los helpers del registro de sesiones.
- Paso 6: el filtro vive en `crates/clawg-cli/src/metrics.rs` y usa `review::DEFAULT_AGENT` del mismo crate, así que la constante no pasó a `clawg-core`. El README suma un párrafo sobre `--with-reviews` y `summary_asked`.
- Paso 7:
  - H10 es un test nuevo del hook, `a_cursor_session_with_several_roots_is_counted_without_a_project`. `a_cursor_session_with_two_roots_registers_no_project` (`tests/binary.rs`) queda como estaba, porque sigue siendo cierto que no se registra ningún proyecto.
  - `cursor_without_one_root_gets_only_the_language_line` cuenta ahora los 2 registros de sesión de sus dos arranques con dos raíces, en lugar de 0, y ningún proyecto.
  - H11 ya pasaba antes del cambio: el daemon contaba una llamada sin proyecto en la sesión sin proyecto, y lo único que faltaba era que el hook la registrara. Queda como test que lo fija.
  - H12 y H13 están en `a_save_with_no_session_in_its_project_falls_to_the_session_without_one`, que también pide que nunca se tome la sesión de otro agente.

- Primera ronda de revisión: `clawg review` no corrió, porque el CLI de Cursor contestó que el equipo llegó a su límite de uso hasta el 2026-12-01. En su lugar corrieron dos `change-reviewer` independientes, como pide el flujo sin el CLI de Cursor, y los dos dieron BLOCKED. Lo que se hizo con cada hallazgo está en Verificación.
- H2 y H4 se corrigieron con la aprobación de la persona el 2026-11-29. H2 pide 8.600, lo que dio la reserva medida de nuevo (1.081 bytes, `LATE_LINES` 1.100) con la sugerencia larga contada en lugar de nombrada; H4 pide las dos que ya se nombraban.

## Verificación

Comprobaciones de cierre sobre `30a16bc5` (primera ronda): `cargo test --workspace --no-fail-fast --target-dir target-test` salió con 0. Una corrida anterior falló una vez en `a_reader_waits_for_a_journal_its_writer_is_removing` (`crates/clawg-core/src/metrics/store.rs`, que este cambio no toca), con el error 32 de Windows; solo pasó 5 de 5, y la suite repetida pasó. `cargo clippy --workspace --all-targets --target-dir target-test -- -D warnings` y `cargo clippy -p clawg-cli --target-dir target-test -- -D warnings` salieron con 0 después de arreglar un `sliced_string_as_bytes` en un test.

Primera ronda, hallazgos de los dos revisores y qué se hizo:
- H2 y H4 no se cumplían como estaban escritos (los dos): corregidos con aprobación (Registro).
- Una sesión cerrada se quedaba con los saves que caían en la sesión sin proyecto, y les abría una fila fantasma, porque el registro de sesiones nunca la olvidaba (los dos): `POST /v1/sessions/end` la olvida (`SessionRegistry::forget`), test `an_ended_session_takes_no_later_save`. Queda documentado el límite de dos sesiones del mismo agente a la vez, una con proyecto y otra sin.
- El arranque podía pasar los 10.000 bytes con nombres de carpeta largos en las sugerencias (los dos): una sugerencia cuyo nombre e id pasan de 128 bytes se cuenta y no se nombra, y `the_late_lines_fit_their_reserve` usa nombres de 255 caracteres.
- El registro de los hooks pasaba a guardar menos de un día de inicios (los dos): los otros hooks escriben en `hook-events.jsonl`, test `the_other_hooks_keep_a_record_of_their_own`.
- El test del plazo del prompt dejaba 500 ms de margen y `stop` y `session-end` no tenían el suyo (los dos): el test pide menos que el plazo para los tres.
- `docs/reference/commands.md` y `data-profiles.md` describían la conducta anterior (los dos), y también HR4 y R3 de la spec de hooks, la entrada de `/v1/sessions/summary` en `daemon.md` y tres comentarios de `hook.rs` (uno): corregidos.
- `CAUSE_BYTES` estaba fuera del plan (los dos): entra como H4b.
- `summary_asked` decía «filas» y «una vez por sesión» (los dos): ahora dice cuántas veces, una por sesión y vida del daemon.
- H11 pasaba antes del cambio y H15 no probaba lo que dice (uno y los dos): `a_cursor_session_with_several_roots_is_counted_without_a_project` sigue la cadena entera hasta la llamada del puente, y `every_hook_but_the_tool_ones_leaves_its_line` pide el resultado de cada evento y que el texto del prompt no llegue a la línea. Que `folder` guarde el `cwd` es como ya lo hacía `session-start` (HR3).
- «Uno más largo llega recortado» no es siempre cierto (uno): ahora dice «puede llegar».
- Sin cambio: la carrera de dos renombres a la vez en `append_rolled` y que `fit_to_budget` pase el presupuesto cuando `workspace.md` sólo ya lo pasa son anteriores al cambio; `LIVE` en la subconsulta de `topic_versions` es correcto hoy.

Segunda ronda, sobre `30a16bc5..263e9f97`, con los dos mismos revisores: uno CLEAN y otro WARNINGS.
- `suggestion_note` tomaba las dos primeras sugerencias antes de dejar afuera las largas, así que nombraba una sola aunque la tercera entrara (los dos): el filtro va antes, test `a_project_too_long_to_name_is_counted_with_the_rest`.
- Con un solo proyecto largo decía «1 other projects» y «otros 1 proyectos» (los dos): ahora dice «another project» y «otro proyecto».
- La mitad de la última aserción de `an_ended_session_takes_no_later_save` no podía fallar, porque `take()` vacía las filas (uno): se toman una vez.
- Olvidar la sesión en cada cierre deja sin contar lo que haga una conversación de Cursor después de un `sessionEnd`, porque Cursor registra su sesión sólo al empezar (uno). En `metrics.db` de prod, leído en sólo lectura el 2026-11-29, las 4 sesiones de Cursor cerraron con `user_close` y ninguna tiene una segunda fila. Queda escrito como límite en el README, y en el uso real se mira si aparece.

Comprobaciones de cierre sobre `e0064fb6`, el último commit de código: `cargo test --workspace --no-fail-fast --target-dir target-test`, `cargo clippy --workspace --all-targets --target-dir target-test -- -D warnings` y `cargo clippy -p clawg-cli --target-dir target-test -- -D warnings` salieron con 0.

Pendiente en local, después de publicar:
- Correr `clawg setup claude-code --profile prod` y `clawg setup cursor --profile prod`. El paso 3 cambia el texto del protocolo, así que cada bloque instalado queda viejo hasta reescribirlo, y cada arranque suma su aviso, de unos 290 bytes.
- A los tres días: la medición de arriba.
- Una conversación de Cursor con varias carpetas: que su sesión aparezca en `clawg metrics sessions` con `key` nulo y que sus saves queden sellados con ella.
- La prueba a mano de Cursor y Claude Code en un mismo proyecto (sale del piloto: «una memoria guardada desde Cursor aparece en Claude Code y al revés»), con una guía en `docs/completed-impl/`.
