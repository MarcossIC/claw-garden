# daily-health — Plan

Corre en: local (la medición final lee `prod` en sólo lectura) · Necesita a la persona: para aprobar este plan

## Problema

La meta de uso diario se cerró el 2026-12-06 con tres criterios: el resumen de la sesión anterior entero en al menos 95 de cada 100 contextos de arranque, `clawg doctor` sin errores y ningún guardado fallido, y más de la mitad de las sesiones que guardan algo con su `session_summary` ([ROADMAP](../../../ROADMAP.md)). Medirlos hoy pide juntar a mano cinco fuentes, y dos de ellas no dicen lo que el criterio pide:

- Los contextos de arranque y sus recortes son gauges de 1 por contexto: `context.retrieval_state` por `state` y `context.cut` por `block` y `state` (`crates/clawg-cli/src/daemon/api/memories.rs:1136-1143`). Un arranque pide el contexto sin consulta, y eso es `state=recent` (`memories.rs:513`, `:525`). `clawg metrics report` da cada métrica por separado (`crates/clawg-cli/src/metrics.rs:70-111`): la proporción hay que calcularla a mano.
- `clawg metrics sessions` da `with_summary_pct` sobre **todas** las sesiones (`crates/clawg-core/src/metrics/session_report.rs:228-230`, `:237`), no sobre las que guardaron algo, que es lo que pide el criterio. La medición del 2026-12-06 tuvo que tomar el 73 % como un piso.
- Los guardados que fallan quedan como `ingest.outcome` con `outcome=failed` (`crates/clawg-core/src/memory/ingest/worker.rs:783-793`) y como eventos `outbox_failed` (`crates/clawg-core/src/memory/ingest/outbox.rs:349`, `:379`, `:542`). Hay que leer las dos cosas por separado.
- Los arranques que no recibieron contexto (`no_daemon`, `timed_out`, …) sólo quedan en `hook-runs.jsonl` (`crates/clawg-cli/src/hook_log.rs:49-73`, `:140-146`). `doctor` muestra los últimos 5 (`crates/clawg-cli/src/doctor/mod.rs:217-219`), así que los de una semana no se ven.
- `doctor` es un estado del momento (`doctor/mod.rs:139`, `Summary` en `doctor/finding.rs:71-76`), no una serie.

La medición del 2026-12-06 se hizo con SQL sobre `metrics.db`, un script sobre `hook-runs.jsonl`, `doctor` y `metrics sessions`. Repetirla de memoria cada tanto lleva a errores.

## Objetivo y fuera de alcance

Que el estado del uso diario se calcule en un solo lugar, con las mismas reglas de la meta, y que se pueda pedir cuando se quiera. Sirve al objetivo 1, porque vigila que lo guardado llegue a la sesión siguiente.

- El cálculo es una función pura de `clawg-core`, `metrics::health::report`. Recibe lo leído y la hora, y devuelve un tipo serializable. No lee archivos.
- `clawg metrics health [--weeks N]` es el primer consumidor. Lee `metrics.db`, `hook-runs.jsonl` y `doctor`, llama a la función e imprime JSON, como `metrics report` y `metrics sessions`.
- Otro consumidor (una ruta del daemon, un aviso en `session-start`, `doctor`) puede usar la misma función más adelante. Ninguno entra en este cambio: no hay uso real todavía.

Fuera de alcance: cambiar qué se mide o cómo se graba, cualquier escritura, el contrato MCP, `memory.db` y los umbrales de la meta.

## Hecho

Una «semana» es la ventana `[now − 7·(k+1) días, now − 7·k días)`, con `k = 0` para la más reciente. Un dato cae en la semana de su hora de inicio: el comienzo del minuto o de la hora del gauge, el `at_ms` del evento o del arranque, y el `started_at_ms` de la fila de sesión.

- H1. Dado una semana con 20 contextos `state=recent` y 1 `context.cut` con `block=last_session,state=recent`, cuando se calcula el reporte, entonces el criterio del resumen MUST dar 19 de 20, el 95 %, y cumplir. → `metrics::health::tests::nineteen_of_twenty_whole_meets`
- H2. Dado 20 contextos de arranque y 2 recortes de `last_session`, entonces el criterio MUST no cumplir. → `metrics::health::tests::eighteen_of_twenty_whole_does_not_meet`
- H3. Un `context.cut` con `state=searched` o sin `state` MUST NOT contar como recorte de un arranque. → `metrics::health::tests::a_cut_of_a_query_is_not_a_cut_of_a_start`
- H4. Dado dos sesiones que guardaron algo y una sola con `session_summary`, entonces el criterio de resúmenes MUST dar 1 de 2 y no cumplir (pide más de la mitad). → `metrics::health::tests::half_of_the_saving_sessions_does_not_meet`
- H5. Una sesión que no guardó nada MUST NOT contar en el criterio de resúmenes. Una sesión de varias filas MUST contar una vez, con su resumen si alguna fila lo guardó. → `metrics::health::tests::only_saving_sessions_count_once_each`
- H6. Dado un `ingest.outcome` con `outcome=failed` en la semana, entonces el criterio de guardados MUST no cumplir. → `metrics::health::tests::a_failed_save_fails_the_week`
- H7. Dado un evento `outbox_failed` en la semana, entonces el criterio de guardados MUST no cumplir. → `metrics::health::tests::an_outbox_failure_fails_the_week`
- H8. Dado dos semanas que cumplen los tres criterios y `doctor` con 0 errores, entonces el veredicto MUST ser `met`. → `metrics::health::tests::two_good_weeks_are_met`
- H9. Dado que una de las dos semanas no cumple, entonces el veredicto MUST ser `not_met`. → `metrics::health::tests::one_bad_week_is_not_met`
- H10. Dado una semana sin ningún contexto de arranque, entonces esa semana MUST quedar `no_data` y el veredicto MUST NOT ser `met`. → `metrics::health::tests::a_week_without_starts_has_no_data`
- H11. Dado dos semanas buenas y `doctor` con 1 error, entonces el veredicto MUST ser `not_met`. → `metrics::health::tests::a_doctor_error_is_not_met`
- H12. Dado que `doctor` no pudo correr, entonces el reporte MUST decirlo, con el motivo, y el veredicto MUST NOT ser `met`. → `metrics::health::tests::doctor_unknown_is_not_met`
- H13. Los arranques que no recibieron contexto por clawg (`no_daemon`, `daemon_error`, `timed_out`, `project_refused`) MUST listarse en su semana, cada uno con su hora, su motivo y su carpeta. Los que inyectaron o dieron un contexto vacío MUST NOT listarse. → `metrics::health::tests::starts_without_context_are_listed_with_their_reason`
- H14. Un dato justo en el borde MUST caer en la semana más reciente, por su hora de inicio. → `metrics::health::tests::the_edge_belongs_to_the_newer_week`
- H15. El reporte MUST decir desde cuándo hay registro de arranques (la línea más vieja de `hook-runs`), para que una semana anterior a esa no se lea como una semana sin fallas. → `metrics::health::tests::the_report_says_where_the_hook_record_starts`
- H16. Dado un `metrics.db` con minutos, sesiones y eventos sembrados, y un `hook-runs.jsonl` con un arranque `timed_out`, cuando `clawg_cli::metrics::health` lee el directorio, entonces el JSON MUST traer las semanas con sus tres criterios y ese arranque. Las sesiones de `clawg review` MUST quedar afuera, como en `metrics sessions`. → `metrics::tests::health_reads_the_data_dir`
- H17. Sin `metrics.db`, `metrics health` MUST fallar con el mismo mensaje que `metrics report`. → `metrics::tests::health_without_metrics_db_says_so`
- H18. `clawg metrics health --weeks 0` MUST ser un error de uso, igual que un valor por encima de 57, las semanas que guardan las horas de `metrics.db`. `--weeks` MUST tener 2 por defecto. → `cli::tests::metrics_health_parses_weeks`
- H19. `clawg metrics health --profile dev` sobre un home de prueba MUST imprimir JSON con `weeks` y `doctor`, y salir con 0. → `tests/binary.rs::metrics_health_prints_the_weeks`
- No cambia nada fuera de `crates/clawg-core/src/metrics/` (un módulo nuevo y su línea en `mod.rs`), `crates/clawg-cli/src/metrics.rs`, `crates/clawg-cli/src/cli.rs`, `crates/clawg-cli/src/main.rs`, `crates/clawg-cli/tests/binary.rs`, `openspec/specs/metrics/spec.md` y `docs/reference/commands.md`.
- No se afloja ni se borra ningún test existente.

## Decisión

**Qué entra en el criterio del resumen.** La meta lo mide sobre contextos de arranque (`context.cut`). Un arranque que no llegó a pedir contexto no deja contexto, así que no cuenta en ese criterio. Se eligió respetar la regla tal como está escrita y listar aparte los arranques sin contexto, cada uno con su motivo:

| Alternativa | Contra |
|---|---|
| Contar como fallas, en el mismo criterio, los arranques sin contexto de `hook-runs` | Cambia la regla de una meta ya cerrada, y mezcla dos fuentes con relojes y retenciones distintas: `hook-runs` rota a los 64 KiB con dos archivos (`hook_log.rs:22-30`), unas dos o tres semanas, mientras los minutos y las horas de `metrics.db` duran 14 y 400 días (`crates/clawg-core/src/metrics/store.rs:29`, `:33`) |
| No mostrarlos | Fueron lo único que la medición del 2026-12-06 encontró para mejorar |

**Dónde vive el cálculo.** Se eligió una función pura en `clawg-core` que recibe tipos propios: los arranques llegan como `Start { at_ms, reason, folder }`, no como el `Run` de `clawg-cli`. Así el cálculo no depende de cómo se graba cada fuente, y lo puede usar el daemon o cualquier binario que lea las mismas fuentes:

| Alternativa | Contra |
|---|---|
| Calcular dentro de `clawg-cli/src/metrics.rs` | Para usarlo desde otro lugar habría que moverlo después, que es justo lo que se pidió evitar |
| Una ruta del daemon ahora | Pide el daemon corriendo para algo que se lee de archivos, y todavía no hay quien la use |

**`doctor` en el reporte.** Es el estado del momento: el reporte lo trae como `doctor: { errors }`, o `{ unknown: motivo }` si no pudo correr, y no se reparte por semanas. El comando lo corre con el mismo perfil. La función recibe sólo el número, así que un consumidor que no quiera esperar a `doctor` le pasa `unknown`.

## Pasos

1. Tests H1 a H15 en `crates/clawg-core/src/metrics/health.rs`, que no compilan. Después, los tipos (`Inputs`, `Start`, `StartReason`, `Doctor`, `HealthReport`, `Week`, `Criterion`, `Verdict`) y `report(inputs, weeks, now_ms)`, con los umbrales como constantes con nombre (`WHOLE_MIN_PCT = 95.0`, más de la mitad de las sesiones que guardan, 0 guardados fallidos, 0 errores de `doctor`). Commit `feat(metrics): compute the daily-use criteria by week`.
2. Tests H16 a H18 en `clawg-cli` (`metrics.rs`, `cli.rs`), que fallan. Después, `MetricsAction::Health { weeks, profile }`, `metrics::health(lang, base_dir, weeks, doctor, now_ms)`, que lee `gauge_rows_since` de `context.retrieval_state`, `context.cut` e `ingest.outcome`, `events_since` y `sessions_since` (sin `review::DEFAULT_AGENT`, como `metrics.rs:61`) y los `session-start` de `hook_log::read_runs`; y `main.rs`, que corre `doctor::run` y le pasa el número. Commit `feat(cli): print the daily-use criteria with clawg metrics health`.
3. Test H19 en `tests/binary.rs`. Después, la spec (`openspec/specs/metrics/spec.md`, un requisito nuevo después de SU11) y `docs/reference/commands.md`. Commit `docs(metrics): describe clawg metrics health`. Si el test pasa sin cambios de código, va en el mismo commit que los documentos.
4. Cierre: la suite y los dos clippy en `target-test`. `clawg review` en modo cambio. La medición local de abajo.

## Registro

- 2026-12-06: la persona aprobó el plan como está.
- Paso 1 (`e121c887`). Desvío: una semana también es `no_data` cuando ninguna sesión guardó algo, no sólo sin contextos de arranque. Sin sesiones que guardan, el tercer criterio no tiene de qué ser «más de la mitad», y llamarlo `not_met` diría que falló una semana sin uso. Los arranques sin contexto se listan del más viejo al más nuevo.
- Paso 2 (`78c9e3f0`). Desvíos:
  - `metrics::command` recibe `doctor` como una clausura que sólo llama `metrics health` (test `the_health_action_asks_doctor_once`), así los otros reportes no esperan a `doctor`. Los tests que ya llamaban a `command` le pasan una que entra en pánico si se la llama.
  - `--weeks` tiene un tope de 57, lo que guardan las horas de `metrics.db` (400 días). Sin el tope, un número enorme reservaría memoria por semana.
- Ronda 1 de `clawg review`, BLOCKED: con el desvío del paso 1, una semana con arranques recortados o con un guardado fallido, pero sin ninguna sesión que guardara, salía `no_data` en vez de `not_met`. Arreglado: un criterio que tiene algo que juzgar y no se cumple decide la semana, y sólo después uno sin datos la deja `no_data` (tests `a_cut_fails_a_week_without_saves`, `a_failed_save_fails_a_week_without_saves` y `a_week_without_saves_and_nothing_failed_has_no_data`). También, por su sugerencia, `health_reads_the_data_dir` siembra un `outbox_failed` y comprueba que se cuenta.
- Paso 3: `metrics_health_prints_the_weeks` pasó sin cambios de código, así que va en el mismo commit que la spec (SU14 de `specs/metrics`) y `docs/reference/commands.md`.

## Verificación

**Cierre** sobre `6a1fce6a`, en Windows y en `target-test`: `cargo clippy --workspace --all-targets -- -D warnings` y `cargo clippy -p clawg-cli -- -D warnings` sin hallazgos, y `cargo test --workspace` pasa.

**Revisión,** con `clawg review` y `grok-4.7-high`, porque el modelo elegido había llegado al límite de uso de Cursor:

- Ronda 1, BLOCKED. Un CRITICAL: una semana con arranques recortados o con un guardado fallido, y sin sesiones que guardaron, salía `no_data`. Arreglado en `ad3c6bb6`, con tres tests. Una SUGGESTION: el test del comando no sembraba ningún `outbox_failed`. Hecha en `e6c8be90`. Un WARNING: el tope de 57 en `--weeks`, que H18 no pedía. Queda, y H18 lo dice ahora.
- Ronda 2, WARNINGS. El tope de `--weeks` otra vez, cerrado al escribirlo en H18. Una SUGGESTION: una semana sin arranques cuyas sesiones que guardaron no llegan a la mitad no tenía test. Lo agrega `6a1fce6a` (`too_few_summaries_fail_a_week_without_starts`).

**Sobre una copia de `prod`,** el 2026-12-07, con la autorización de la persona. Se copió `metrics.db` con `sqlite3 ".backup"` desde `?mode=ro` y los `hook-runs*.jsonl` a un home de prueba. Se comprobó antes que el binario lee `CLAWG_TEST_HOME` y se corrió `clawg metrics health --profile dev --weeks 2`. La copia se borró al terminar.

| Semana | `whole_summary` | `failed_saves` | `summaries` | arranques | sin contexto | veredicto |
|---|---|---|---|---|---|---|
| 2026-11-30 00:13 a 2026-12-07 00:13 | 73 de 73 | 0 y 0 | 53 de 53 | 76 | 3: `timed_out` 12-04 15:40 (dfsm-dashboard), `no_daemon` 12-05 10:39 (equinox), `no_daemon` 12-06 23:07 (claw-garden) | `met` |
| 2026-11-23 00:13 a 2026-11-30 00:13 | 86 de 95 (90,5 %) | 0 y 0 | 41 de 46 | 100 | 1: `timed_out` 11-27 15:50 (dfsm-dashboard) | `not_met` |

- Un SQL propio sobre la misma copia y las mismas ventanas da los mismos números en las dos semanas: 73 contextos y 0 recortes; 95 y 9; 53 de 53 y 41 de 46 sesiones que guardaron con su resumen.
- Los 3 arranques sin contexto son los de la medición a mano, y los 76 arranques son los 73 contextos más esos 3.
- La medición a mano había sumado 75 contextos del 11-30 al 12-06, cuando sus días suman 72. El ROADMAP se corrigió en `2851f1e4`.
- El veredicto total da `not_met`, como tiene que dar: la semana anterior al arreglo no cumple. Además `doctor` da 1 error en el home de prueba (`path shadowed`, porque corre el binario de debug y no el instalado); el `doctor` de `prod` da 0.
