# test-suite-audit — Plan

Corre en: local (Windows, `target-test`) · Necesita a la persona: no; lo que queda fuera de alcance se le presenta al cerrar

## Problema

La suite (`cargo test --workspace`) pasa entera en local: la línea base de esta rama, con `target-test` recién limpio, terminó con código 0 en 299 s. Pero tiene tests que fallan a veces, tests que no pueden fallar y restos que las reglas del repositorio prohíben.

**Flakes del CI.** Se sacaron con `gh run view <id> --log-failed` de las corridas fallidas de `develop` y de ramas. Para cada uno, el historial posterior de su archivo dice si ya se arregló.

Siguen abiertos:

- **`metrics.db` de solo lectura.** `binary::a_review_saves_its_report_in_the_project` falló con «could not read …metrics.db: attempt to write a readonly database» (corrida 48560759221, Windows). El lector ya espera 5 s a que se vaya el journal del escritor (`crates/clawg-core/src/metrics/store.rs:37`, `:182-192`). El test lee después de `stop` (`crates/clawg-cli/tests/binary.rs:1531`), que espera a que el daemon salga (`binary.rs:1248-1251`, `:313-322`). El código no muestra quién deja el journal en su lugar más de 5 s.
- **El hook stop sin respuesta.** `a_stop_hook_blocks_once_and_exits_0` leyó un stdout vacío (`binary.rs:2081`; corridas 45176544005 y 45170190724, Windows). El proceso `clawg hook stop` no contestó dentro de `STOP_DEADLINE`, 3 s (`crates/clawg-cli/src/hook.rs:50`). La corrida 45176544005 es de `53d9f057`, que ya trae el paso de 1 s a 3 s de `0170a7db`.
- **El arranque de sesión vacío.** `hook::tests::session_start_in_a_declared_subfolder_reads_its_project` falló una vez en local durante la suite completa y pasó aislado 5 de 5.

Ya arreglados después de fallar, así que este cambio no los toca:

- «the test directory … is still held (os error 32)» (`crates/clawg-core/src/test_dir.rs:51-67`), en `db::tests::a_database_from_the_previous_version_opens_with_its_imports_as_they_were`, `backup::tests::a_failed_snapshot_leaves_no_file_behind` y cuatro de `eval_api::tests` (corridas 46402451553, 44580908568 y 44542309119, Windows, hasta el 2026-11-30). Lo arregló `33323fec` («close every store a test opens on disk before it ends», 2026-11-30), y un caso de `tests/conventions.rs` lo vigila. No volvió a fallar en el CI;
- `a_merge_waits_for_the_saves_of_its_projects`, con `46ffde8a`;
- `a_killed_daemon_leaves_its_run_not_stopped`, con `a7f73375`;
- `mcp::server::tests::a_daemon_stopped_mid_session_is_reported_without_starting_one`, con `dbb530c4` («keep a stopped daemon's port from going to another test»);
- `daemon::api::portability::tests::a_request_that_goes_while_its_file_is_read_holds_the_slot_and_starts_no_job`, con `04d96f2a` y `d4257175`.

**El plazo del proceso `clawg hook` en los tests de punta a punta.** `main.rs:137` le pasa `hook::deadline_of(event)` a `respond_and_record`, y `binary.rs::hook_in` (`binary.rs:2818-2835`) corre el binario sin otro plazo. Ningún test de `binary.rs` trata de ese plazo. El binario que corren esos tests es un build `testing` de clawg-core (`binary.rs:7-10`), y clawg-core ya tiene overrides que sólo un build así lee, como `default_port_override` y `release_url_override` (`crates/clawg-core/src/build_info.rs:53-61`, `:154-177`).

**Plazos de producción dentro de tests que no tratan del plazo.** Los tests de `hook.rs` pasan las constantes de producción a `respond`, `respond_with_run`, `respond_and_record`, `respond_reading`, `start_run` y a los helpers `after` (`hook.rs:2300-2302`) y `stop` (`hook.rs:1288-1289`). Son `HOOK_DEADLINE` y `STOP_DEADLINE` de 3 s (`hook.rs:35`, `:50`), `SESSION_END_DEADLINE` de 1 s (`:39`), `POST_TOOL_DEADLINE` de 300 ms (`:44`) y `deadline_of(event)` (`:65-72`), entre `hook.rs:1163` y `:2965`.

Con la suite en paralelo, un plazo vencido no se ve como tal: `respond` devuelve `None`, y el helper de `:1201` lo convierte en `""` con `unwrap_or_default()`. El propio código documenta una lectura de 785 ms con la máquina cargada (`hook.rs:80-85`), más del doble de los 300 ms de `after`.

En los otros crates:

- `api.rs` espera las filas 2 s como mucho (`crates/clawg-cli/tests/api.rs:428-438`).
- `drain_worker` (`crates/clawg-core/src/memory/ingest/worker.rs:1274-1280`), con 28 llamadas, le da 500 ms al worker para vaciarse y salir.

Ninguno de los dos falló en el CI.

**Tests que dependen de la hora a la que corren.** Los tres fallan si la corrida cruza la medianoche UTC o si el reloj salta:

- rag-eval pone la fecha UTC en el nombre del archivo de resultados al correr (`crates/clawg-eval/src/bin/rag-eval/main.rs:593`, `:1706-1713`), y los tests la vuelven a calcular después para encontrarlo (`main.rs:2532`, `:2665`, `:2898`, `:2998`, `:3139`, `:3254`, `:3383`, `:3470`, `:3505`).
- `prompt_builder::tests::a_context_without_a_query_or_pairs_is_the_same_as_before` (`crates/clawg-core/src/memory/retrieval/prompt_builder.rs:4025-4034`) siembra con la hora actual y calcula «hoy» con otra lectura del reloj.
- `clock::tests::now_reads_a_plausible_present_instant` (`crates/clawg-core/src/memory/domain/clock.rs:146-152`) exige que dos lecturas de `SystemTime` estén a menos de 100 ms. Ese reloj puede saltar hacia atrás, o un hilo puede quedar parado más que eso.

**Tests que no pueden fallar, o que repiten a otro.** Verificados leyendo cada uno:

- `access::tests::flush_db_error_does_not_panic_worker` (`crates/clawg-core/src/memory/retrieval/access.rs:566-590`) no tiene ninguna aserción, y `record` descarta el error de envío (`access.rs:129`). Un worker que muere en el primer error lo pasa igual.
- `db::tests::idempotent_migrations_second_open` (`db.rs:3045-3061`) abre dos bases en memoria distintas (`new_for_test`, `db.rs:293-308`), así que ninguna migración corre dos veces. Lo que su nombre promete ya lo prueba `a_v8_database_opens_unchanged_under_grouped_migrations` (`db.rs:800-839`), que vuelve a correr las migraciones sobre la misma conexión y compara el historial.
- `events::tests::memory_event_is_send` (`crates/clawg-core/src/memory/domain/events.rs:164-168`) repite el `const _` de `:150-156`, que ya lo comprueba en cada compilación.
- `events::tests::memory_event_fields_round_trip` (`events.rs:170-189`) arma un struct y lee dos de sus propios campos.
- `events::tests::sender_dropped_does_not_panic` (`events.rs:322-342`) termina en `let _ = result`.
- `clock::tests::from_sql_accepts_a_negative_integer` (`clock.rs:154-158`) sólo mira `is_ok()`.

**Tests que se rompen sin que cambie el comportamiento.**

- El número de migraciones está escrito como `35` en `db.rs:838`, `:3060` y `:3519`, así que cada migración nueva obliga a editar tests que no tratan de ella. `backup::known_migrations()` (`backup.rs:43`) ya da la lista.
- `backup::tests::a_snapshot_in_a_transaction_says_why_it_failed` (`backup.rs:1247-1275`) fija el texto de SQLite `cannot VACUUM from within a transaction` dos veces, cuando lo suyo es que el mensaje de clawg nombre la causa.
- `metrics::store::tests` fija `attempt to write a readonly database` (`metrics/store.rs:905`), cuando el código decide por `ErrorCode::ReadOnly` (`metrics/store.rs:186`).

**Basura que las reglas prohíben.** `.claude/CLAUDE.md` y `openspec/config.yaml` dicen que el código no nombra planes y que un test no deja nada en el temp del sistema.

- Etiquetas de plan:
  - `WAL-1` … `WAL-4`, además fuera de orden, en `db.rs:2989`, `:3003`, `:3017` y `:3031`;
  - «the plan D2 and D3 describe» en `crates/clawg-core/src/memory/embedding/chunker/token_splitter.rs:437`, y «where D3 says» en `:475`.
- Un número de tests escrito en un comentario, «all 801 tests green»: en `db.rs:683` y en `crates/clawg-core/src/memory/revision/contradiction.rs:717`.
- Archivos en el temp del sistema que un test que falla deja atrás, porque se borran a mano y no con un guardián:
  - **rag-eval, `golden.rs:817-887`.** El borrado va justo después de `load`, así que un pánico en `write` o en `load` deja el archivo. rag-eval ya tiene `test_temp::TempPath`, que borra en `Drop`.
  - **revision-eval, `run.rs`, `store.rs:811-822` y `main.rs:639-652`.** Toman `run::scratch_dir()` (`run.rs:126-128`) y borran al final, después de las aserciones.
  - **`worker.rs:3913`, `unique_temp_dir`.** Borra al final y además traga el error con `.ok()`.
  - **`eval_api.rs:2385-2402`.** Borra al final.

**Un test de minuto entero.** `revision-eval::tests::a_result_header_names_the_model_contract_and_the_set_hash` (`crates/clawg-eval/src/bin/revision-eval/main.rs:681-708`) pasa de 60 s en la línea base, y su binario tarda 66,8 s, cuando sus otros 122 tests suman unos segundos. Corre las 40 cadenas de `data/revision-chains.json` con todas las frases MUST de `openspec/specs/` como distractores (`:683-684`, `run.rs:132-150`).

## Objetivo y fuera de alcance

**Objetivo.** Una suite en la que un rojo signifique un bug:

- ningún test que no trate de un plazo depende de que un plazo de producción alcance con la máquina cargada;
- ningún test pasa sin poder fallar;
- ningún test se rompe por un cambio que no toca lo que prueba;
- ningún test deja archivos en el temp del sistema;
- ningún test ni comentario nombra un plan.

Sirve a todos los objetivos del producto por igual (se marca el 1): la suite es lo que protege la base de la persona en cada cambio.

**Fuera de alcance**, aunque la auditoría lo encontró:

- **Arreglar en producción la causa del flake de `metrics.db`.** Si la reproducción de H12 encuentra que el archivo lo retiene código de clawg, la causa se anota bajo `Registro` y va a otro cambio: este no toca código fuera de los tests.
- **Código de producción que existe sólo para los tests.** `ReembedMode::Normalize` y `ReembedRow.existing` (`crates/clawg-core/src/memory/upkeep/maintenance.rs:508-760`) tocan el re-embebido de las memorias guardadas. Los espías `#[cfg(test)] READS` (`crates/clawg-core/src/memory/embedding/model_download.rs:869-1081`) tocan la descarga del modelo. Sacarlos cambia caminos de datos guardados y pide su propio cambio.
- **Los 15 tests `#[ignore]` que ningún CI corre.** Todos dan su motivo. Entre ellos está el único guardián bit a bit de los vectores de E5 (`crates/clawg-core/tests/e5_golden.rs:320`). Correrlos en el CI pide descargar allí el modelo real.
- **Los tests que fijan valores documentados o de configuración** (`crates/clawg-cli/src/update/client.rs:518`, `crates/clawg-cli/src/relevance.rs:66` y similares). Cada uno es un tripwire deliberado de un valor que la documentación o el contrato publican.
- **Los tests de humo sin aserción que fallan si algo entra en pánico.** `db::tests::ensure_vec0_idempotent` (`db.rs:2569-2575`), `migrations::tests::runner_is_accessible` (`crates/clawg-core/src/memory/store/migrations.rs:86-91`) y `events::tests::memory_source_exhaustive_match` (`events.rs:198-208`) prueban algo que el compilador no garantiza solo.
- **Los casos que ya existen en `crates/clawg-cli/tests/conventions.rs`.** Es el mecanismo del repositorio para convertir las correcciones en checks (`.claude/skills/change-workflow/SKILL.md`, «Corrections become checks»). Este cambio le suma dos casos (H1, H8) y no toca los que hay.
- **`api.rs::search_honours_and_caps_the_limit`** (`api.rs:1392-1420`). Su segunda mitad prueba que un límite absurdo no se rechaza (el 200 contra un 400). El tope lo prueba `clamp_search_limit_caps_at_the_maximum` (`crates/clawg-cli/src/daemon/api/memories.rs:1524`).
- **Tiempos de clawg-core medidos con el reloj real, con margen amplio, que no fallaron en el CI.** Arreglarlos bien pide un gate o un plazo inyectable en código de producción:
  - la razón de 25× de `crates/clawg-core/src/memory/retrieval/search.rs:3761-3810`, que su propio comentario mantiene como segunda señal;
  - `worst < 300 ms` en `crates/clawg-core/src/memory/portability/import.rs:5080`;
  - `crates/clawg-core/src/memory/store/conn_probe.rs:84-88`;
  - `search.rs:5262-5290`;
  - `ticks >= 5` en `model_download.rs:1839-1866`;
  - la constante `ROOT_COMMIT_WAIT` de 1 s que espera a `git` (`crates/clawg-core/src/memory/projects/identity.rs:277`).
- **El `set_var` sin deshacer de `crates/clawg-core/src/build_info.rs:363-388`.** En ese binario ningún otro test lee esas variables.

## Hecho

- **H1.** Dado un test de `hook.rs` que no trata de un plazo, cuando llama a `respond`, `respond_with_run`, `respond_and_record`, `respond_reading`, `respond_reading_at`, `start_run`, `after` o `stop`, entonces MUST pasarle `TEST_DEADLINE`, de 30 s. Lo prueba un caso nuevo de `crates/clawg-cli/tests/conventions.rs`, `production_hook_deadlines_appear_only_in_the_tests_of_a_deadline`, que falla hoy.
- **H1b.** `HOOK_DEADLINE`, `STOP_DEADLINE`, `SESSION_END_DEADLINE`, `POST_TOOL_DEADLINE` y `deadline_of(` MUST aparecer, dentro de `mod tests` de `hook.rs`, sólo en esta lista cerrada de tests de plazo:
  - `a_stop_against_a_silent_daemon_returns_by_its_deadline`
  - `a_session_end_without_a_daemon_or_an_id_does_nothing`
  - `a_session_start_out_of_time_still_leaves_its_line_by_the_deadline`
  - `a_prompt_out_of_time_still_leaves_its_line_by_the_deadline`
  - `cursor_and_other_tools_get_nothing_after_a_tool`
  - `a_daemon_that_never_answers_gives_nothing_by_the_deadline`, que ya usa su propio plazo de 300 ms (`hook.rs:1615`)

  Las comparaciones de `deadline_of` con una constante (`hook.rs:1383`, `:1456`, `:2361`) están dentro de tests de esa lista.

  `a_block_that_never_reads_costs_the_notice_and_not_the_memory` sale de la lista: su llamada pasa a `TEST_DEADLINE`. Su cota (`hook.rs:2176`) MUST quedar en `LANGUAGE_WAIT + Duration::from_secs(2)`, por debajo de los 10 s de la lectura retenida (`:2165-2168`), para que una espera sin límite siga haciéndolo fallar.
  
  El mismo caso de H1 lo prueba.
- **H2.** `api.rs::Harness::wait_for_rows` (`api.rs:428-438`) y la espera del outbox de `a_failed_save_is_retried_by_its_operation_id` (`api.rs:1104-1110`) MUST esperar hasta 30 s. Lo comprueba `rg -n 'for _ in 0\.\.40' crates/clawg-cli/tests/api.rs`, que hoy da las líneas 429 y 1104 y después no da nada. Ningún test falla hoy de forma determinista por este plazo.
- **H2b.** `worker.rs::tests::drain_worker` MUST esperar al worker hasta 30 s, y MUST seguir fallando si el worker no sale o entra en pánico. Lo mismo vale para la espera igual de `worker.rs:1496`. Lo comprueba `rg -n 'from_millis\(500\), handle' crates/clawg-core/src/memory/ingest/worker.rs`, que hoy da las líneas 1276 y 1496 y después no da nada.
- **H3.** Dado un test de rag-eval que lee su archivo de resultados, entonces MUST aceptar el nombre con la fecha leída antes o después de la corrida, y MUST seguir fallando si el prefijo no es una de esas dos fechas. Lo prueba `results_file_accepts_the_date_on_either_side_of_the_run`, un test nuevo del helper, que falla hoy porque el helper no existe.
- **H3b.** `prompt_builder.rs::a_context_without_a_query_or_pairs_is_the_same_as_before` MUST aceptar la fecha de antes o la de después de sembrar.
- **H3c.** `clock.rs::now_reads_a_plausible_present_instant` deja de exigir la distancia entre dos lecturas y MUST conservar que la lectura cae después de 2020. Es la única aserción que este cambio quita.
- **H4.** Dado un flush que falla, entonces el worker de accesos MUST seguir registrando: un acceso registrado después MUST llegar a `access_count` cuando el tracker se apaga.
  - Cómo se provoca el fallo: un trigger `BEFORE UPDATE ON memory WHEN NEW.access_count >= 500` con `RAISE(ABORT)`. El primer lote suma 500 accesos y falla. El segundo suma 1 y pasa. El conteo final MUST ser 1: daría 500 o más si el primer flush no hubiera fallado, y 0 si el worker hubiera salido.
  - Lo prueba `access.rs::tests::a_failed_flush_leaves_the_worker_flushing`, que reemplaza a `flush_db_error_does_not_panic_worker`.
  - Se ve fallar primero con un `break` sembrado a mano después del flush, que después se descarta.
- **H5.** `clock.rs::from_sql_accepts_a_negative_integer` MUST comparar con `TimestampMs::from_unix_millis(-1)`. La otra mitad, reforzar `events.rs::sender_dropped_does_not_panic`, la reemplazó su borrado (H9).
- **H6.** El número de migraciones esperado en `db.rs:838`, `:3060` y `:3519` MUST salir de `backup::known_migrations().len()`. Lo comprueba `rg -n ', 35\b|== 35|35,' crates/clawg-core/src/memory/store/db.rs`, que después no da ningún conteo de migraciones.
- **H7.** `backup.rs::a_snapshot_in_a_transaction_says_why_it_failed` MUST afirmar que el mensaje es `could not write the snapshot <ruta>: <causa>`, con la causa tomada de `Error::source`, y que la causa es un error de SQLite. El test de `metrics/store.rs:905` MUST comparar `ErrorCode::ReadOnly`. Ninguno de los dos contiene después un texto de SQLite.
- **H8.** Ningún archivo de `crates/` nombra una etiqueta de plan (`WAL-1` a `WAL-4`, «plan D2», «D3 says») ni un número de tests en verde. Lo prueba un caso nuevo de `conventions.rs`, `no_source_names_a_plan_label_or_a_test_count`, que falla hoy en `db.rs` y `token_splitter.rs`. El caso no se mira a sí mismo, porque nombra esos patrones.
- **H9.** Se borran cuatro tests, y ningún otro (el cuarto lo aceptó la persona, ver `Registro`):
  - `events.rs::memory_event_is_send`, que repite el `const _` de `events.rs:150-156`;
  - `events.rs::memory_event_fields_round_trip`, que lee lo que acaba de escribir;
  - `db.rs::idempotent_migrations_second_open`, cuya promesa ya prueba `db.rs:800-839`;
  - `events.rs::sender_dropped_does_not_panic`, que prueba el canal `mpsc` de tokio y no código de clawg. Reemplaza la mitad de H5 que pedía reforzarlo.
- **H10.** Dado un test que falla en `golden.rs`, en revision-eval, en `worker.rs::tests` o en `eval_api.rs::tests`, entonces no MUST quedar nada suyo en el temp del sistema: cada uno toma su directorio de un guardián que borra en `Drop`.
  - rag-eval usa `TempPath`. clawg-core usa `test_dir()`. revision-eval usa uno propio en su módulo de tests, y `run::scratch_dir()` queda como está, porque lo usa una corrida `--fake` (`main.rs:345`, `:406`, `:485`).
  - Lo comprueba `rg -n 'remove_dir_all|remove_file' <esos módulos de test>`, que después no da ningún borrado al final de un test.
- **H11.** `a_result_header_names_the_model_contract_and_the_set_hash` MUST conservar sus siete aserciones (`main.rs:700-707`) y el set publicado. Sus distractores MUST ser unas pocas frases escritas en el test, no `openspec/specs/`, y MUST tardar menos de 15 s (eran 10 s; la persona aceptó el cambio, ver `Registro`). Lo comprueba `cargo test -p clawg-eval --bin revision-eval --target-dir target-test a_result_header`, que hoy pasa de 60 s.
- **H13.** Dado un build `testing` con `CLAWG_TEST_HOOK_DEADLINE_MS`, cuando corre `clawg hook`, entonces MUST usar ese plazo en vez de `deadline_of(event)`. Un build sin `testing` MUST ignorarlo. Lo prueban dos tests nuevos de `build_info.rs`, uno por build, como `update_overrides_are_read_only_in_a_test_build` (`build_info.rs:361-388`). `binary.rs::hook_in` MUST fijarlo en 30 000 para cada hook que corre.
- **H12.** El flake de `metrics.db` (`a_review_saves_its_report_in_the_project`) MUST correrse bajo carga antes de cualquier otro paso, desde la raíz del repositorio y con `CLI` y `CORE` puestos en los binarios que nombra `cargo test -p clawg-cli --test integration --no-run --target-dir target-test` y `cargo test -p clawg-core --lib --no-run --target-dir target-test`:

  ```
  for i in $(seq 30); do "$CLI" a_review_saves_its_report_in_the_project & "$CORE" -q; wait; done
  ```

  - Si se reproduce, la causa se busca en el log del daemon y en los archivos que quedan junto a `metrics.db`. Una causa en el test se arregla en este cambio, y una causa en producción se anota y sale de alcance.
  - Si no se reproduce, queda anotado bajo `Registro` con el comando y lo que devolvió.
  - Nunca se arregla subiendo una espera.
  - La misma carga corre una vez sobre los seis tests de «still held», para confirmar que `33323fec` los cerró.
- Nada cambia fuera de: los módulos `#[cfg(test)]` y los archivos `tests/` de los tres crates, los módulos de tests de los binarios de clawg-eval, y para H13 `crates/clawg-core/src/build_info.rs` y `crates/clawg-cli/src/main.rs:137`. Las dos líneas de `token_splitter.rs` de H8 están dentro de su `mod tests` (`token_splitter.rs:290-1231`).
- Ningún test se afloja. Cada uno de los cambiados MUST seguir fallando ante el bug que dice atrapar. Las únicas excepciones son la aserción de H3c y los cuatro borrados de H9.

## Decisión

**El plazo de los tests de hooks.** Se elige un `TEST_DEADLINE` de 30 s que los tests que no tratan del plazo pasan explícitamente. Alternativas descartadas:

- **Subir las constantes de producción.** Cambia lo que el cliente ve y rompe lo que los plazos protegen: que el hook termine antes de que Claude Code lo cancele.
- **Leer el plazo de una variable de entorno en los tests unitarios.** Los tests de `hook.rs` llaman a `respond` en el mismo proceso, y ahí el plazo ya es un argumento.
- **Correr los tests de hooks en serie.** Baja la carga, pero no la quita: el CI de Windows carga la máquina igual con otros binarios.

**El plazo del proceso `clawg hook` en los tests de punta a punta.** Se lee de `CLAWG_TEST_HOOK_DEADLINE_MS` sólo en un build `testing`, como ya se leen el puerto y la URL de releases. El `TEST_DEADLINE` de arriba no llega a este caso, porque el proceso no recibe el plazo como argumento. Un flag nuevo de `clawg hook` sería una opción pública que sólo usan los tests.

**El flake de `metrics.db`.** Se reproduce antes de tocarlo. Sin una reproducción no se sabe si el handle es de clawg (un hilo de conexión que cierra tarde) o de fuera (el antivirus del runner), y una espera más larga sólo escondería el primer caso.

## Pasos

Un paso, un commit, comprobado con los tests de los archivos que cambia.

1. Plazo de test en `hook.rs` (H1, H1b). El caso de convención se ve fallar primero.
2. Esperas cortas en `api.rs` y `worker.rs` (H2, H2b). El `rg` de cada criterio da su línea antes del cambio.
3. Tests que dependen de la hora (H3, H3b, H3c). El test del helper se ve fallar primero.
4. Aserciones débiles (H4, H5). Cada test se ve fallar primero contra un bug sembrado a mano y descartado.
5. Borrados (H9).
6. Literales frágiles (H6, H7).
7. Etiquetas de plan y números de tests (H8). El caso de convención se ve fallar primero.
8. Temporales con guardián (H10).
9. El test lento de revision-eval (H11). Se mide su tiempo antes y después.
10. El flake de `metrics.db` (H12). La reproducción corre antes de los pasos 1 a 9, porque no cambia código. Este paso sólo existe si encuentra una causa en el test.
11. El plazo de los hooks de punta a punta (H13). Los dos tests de `build_info.rs` se ven fallar primero.

## Registro

- 2026-12-19. El pedido llegó como objetivo de sesión, y el plan se trató como trabajo autónomo: lo aprueba la revisión. Tres rondas en modo plan, con `clawg review` (sesiones `9558ea37`, `5878c188` y `b8bb11f0`) y `change-reviewer`. Las tres terminaron en BLOCKED.
- Lo que cambió entre rondas:
  - Ronda 1. Tres flakes que el plan daba por abiertos ya estaban arreglados (`46ffde8a`, `a7f73375` y `dbb530c4`). `git log -G` no los veía porque el arreglo no tocaba la línea del nombre del test. Se sumó `STOP_DEADLINE`. H4 pasó a un trigger para que se pueda comprobar. Se sacaron de los borrados tres tests de humo que sí cubren algo. H7 conserva el mensaje de clawg.
  - Ronda 2. Los flakes «still held» ya estaban arreglados (`33323fec`). Entró H13, porque el binario de `binary.rs` es un build `testing`. Se sumaron `api.rs:1105` y `worker.rs:1496`.
- Al cerrar la ronda 3, todo lo de H1 a H12 quedó sin hallazgos críticos abiertos. Los abiertos son todos de H13 (ver `Verificación`). Por la regla de tres rondas, el plan no se corrige más y vuelve a la persona.
- 2026-12-19. La persona eligió implementar H1 a H12 y dejar H13 fuera, para un cambio aparte. El flake de punta a punta del hook stop (`a_stop_hook_blocks_once_and_exits_0`) sigue abierto, y los hallazgos de H13 quedan en `Verificación` para ese cambio. Es la aprobación del plan. El paso 11 no se hace.
- 2026-12-19. Confirmación de «still held» (H12), corrida antes de cualquier cambio. El comando fue 30 vueltas del binario de la librería de clawg-core filtrado a `a_failed_snapshot_leaves_no_file_behind`, `a_database_from_the_previous_version_opens_with_its_imports` y `eval_api::tests`, con `--test-threads 16`, cada una con otra corrida entera del mismo binario al lado.
  - Las 30 vueltas filtradas pasaron, así que `33323fec` los cerró.
  - Una de las 30 corridas de carga falló en otro test: `metrics::store::tests::a_reader_waits_for_a_journal_its_writer_is_removing` (`crates/clawg-core/src/metrics/store.rs:895-913`). El `remove_file` del hilo que hace de escritor (`:909`) dio «os error 32»: el lector, mientras espera, abre el journal para decidir si deshacerlo, y en Windows un archivo abierto no se borra. El test además espera con `sleep(150 ms)`.
  - La causa está en el test: un escritor real reintenta el borrado (SQLite lo hace en Windows). Por la regla de H12 se arregla en este cambio. El borrado se reintenta ante esa violación de acceso hasta un plazo. La pausa de 150 ms se queda: no espera ninguna condición, sólo hace que el lector ya esté esperando cuando el journal se va, y sin ella el test dejaría de probar la espera.
- Paso 1: el caso de convención falló primero con 38 funciones de `hook.rs` y pasó después. Los 86 tests de `hook::` pasan en 1,4 s.
- Paso 2: con la carga de la reproducción de H12 al lado, `api::a_folder_moved_without_origin_registers_into_its_project` falló una vez en `api.rs:3267` (la raíz del repositorio movido) y pasó aislado. Ese camino depende de `ROOT_COMMIT_WAIT`, la espera de 1 s a `git` (`identity.rs:277`) que el plan deja fuera de alcance. Queda como evidencia para ese cambio.
- Paso 2: la reproducción de H12 se detuvo en la vuelta 6 de 30, con las 6 en verde: tenía tomados los binarios de test que los pasos siguientes recompilan. Se completa al final.
- Paso 3: `results_file_accepts_the_date_on_either_side_of_the_run` se vio fallar con un `run_dates` sembrado que no acepta la fecha de ayer.
- Paso 4: `a_failed_flush_leaves_the_worker_flushing` se vio fallar (0 en vez de 1) con un `break` sembrado después del flush del worker.
- Paso 4, desviación: `events::tests::sender_dropped_does_not_panic` se borra en vez de afirmar `is_err()`. Lo que prueba es que `send` falla con el receptor soltado, y eso es el canal `mpsc` de tokio, no código de clawg: es el antipatrón «comportamiento por defecto del framework». Con este, los borrados son cuatro.
- Paso 5: borrados los tres tests de H9. `cargo test -p clawg-core --lib -- domain:: store::db` en verde.
- Paso 6: `rg -n ', 35\b|== 35|35,' crates/clawg-core/src/memory/store/db.rs` no da nada, y ningún test de `backup.rs` ni de `metrics/store.rs` contiene un texto de SQLite. La aserción de que la causa es de SQLite no es vacía: pasa porque `Error::source` llega hasta el `rusqlite::Error`.
- Paso 7: el caso de convención falló primero con las ocho líneas esperadas y ninguna otra de `crates/`, y pasó después.
- Paso 8, desviación: revision-eval no usa `TempPath`. Su código exige que el directorio de trabajo se llame con `WORK_DIR_PREFIX` y cuelgue directo del temp (`run.rs:539-554`), y `TempPath` pone su propio nombre. Se agregó `store::fixtures::Owned`, que toma una ruta ya elegida y la borra al soltarse. `scratch_dir()` de producción no cambió.
- Paso 9, criterio no alcanzado: `a_result_header_names_the_model_contract_and_the_set_hash` bajó de 66,8 s a 10,7 s (tres corridas: 11,16, 10,76 y 10,67 s), con las siete aserciones y el set publicado. Los 10 s de H11 no se alcanzan sin achicar el set publicado, que H11 manda conservar, así que no se achica. Lo que queda es el costo de las 40 cadenas en los cinco brazos.
- Paso 10: con el reintento, `a_reader_waits_for_a_journal_its_writer_is_removing` pasó 100 de 100 veces con dos corridas enteras de la librería de clawg-core al lado. Antes había fallado 1 de 30 con una sola.
- H12: `a_review_saves_its_report_in_the_project` pasó 30 de 30 vueltas, con la librería de clawg-core entera al lado (1820 s). Antes había pasado 6 de 6 en la corrida interrumpida. Las 30 corridas de carga también pasaron. El flake de `metrics.db` no se reproduce en local, así que no hay causa que arreglar en este cambio. Queda abierto para el CI de Windows.
- Revisión del cambio, ronda 1: `clawg review` no corrió. Cursor no tenía cuota para el modelo elegido, para `grok-4.7-high` ni para `auto` (sesiones `f7ef1ff9` y `648a787b`). Como pide el flujo sin la CLI de Cursor, `change-reviewer` toma su lugar. `change-reviewer` dio BLOCKED:
  - por H12, que todavía corría;
  - por H11, 10,7 s contra menos de 10 s;
  - por el cuarto borrado de H5 y H9.
- 2026-12-19. La persona aceptó 10,7 s para H11, conservando el set publicado (el límite pasa a 15 s), y aceptó dejar borrado `sender_dropped_does_not_panic`.
- Avisos de la ronda 1, aplicados:
  - `Owned` hace fallar el test si una ruta sigue tomada, como `TempPath`.
  - El reintento del journal falla enseguida ante `NotFound`.
  - El comentario de `wait_for_rows` ya no dice 2 s.
  - `results_file_accepts_the_date_on_either_side_of_the_run` usa una sola lectura del reloj (`results_file_at`).
  - La espera de salida del worker de `worker.rs:1444-1450` pasa a 30 s.
  - La espera de 500 ms de `worker.rs:4514` se queda, porque es lo que prueba que el drenaje corta la espera del reintento.

## Verificación

**Controles de cierre**, sobre `a02c287a`, el último commit con código, en Windows con `target-test`:

- `cargo test --workspace --target-dir target-test`: código 0, en 173 s. La línea base antes del cambio tardaba 299 s, y el binario de revision-eval bajó de 66,8 s a unos 12 s.
- `cargo clippy --workspace --all-targets --target-dir target-test -- -D warnings`: sin hallazgos. En la primera pasada marcó ocho referencias innecesarias, que arregló `008e733a`.
- `cargo clippy -p clawg-cli --target-dir target-test -- -D warnings`: sin hallazgos.

**Revisión del cambio.** `clawg review` no corrió, porque Cursor no tenía cuota (ver `Registro`). `change-reviewer` lo reemplazó en dos rondas:

- Ronda 1: BLOCKED.
  - Por H12, todavía en curso. Después pasó 30 de 30 y quedó anotado.
  - Por H11 y el cuarto borrado. La persona aceptó los dos, y H9, H11 y H5 se enmendaron.
  - Hubo cuatro avisos más, aplicados en `a02c287a`.
- Ronda 2: WARNINGS. El único aviso era que H5 y la cerca no reflejaban el cuarto borrado, y se corrigió en este texto.

**Pendiente**, que sólo se ve en el CI:

- Que los flakes de Windows no vuelvan: `metrics.db` de sólo lectura no se reprodujo en local, y el de `a_stop_hook_blocks_once_and_exits_0` sigue abierto con H13.
- Los tests `#[cfg(unix)]` de `binary.rs` no corren en Windows. Este cambio no los tocó.

**Hallazgos abiertos de la revisión del plan, todos de H13, que la persona dejó para otro cambio:**

- **CRITICAL (los dos revisores). H13 no prueba que `main.rs:137` aplique el override.** Los dos tests de `build_info.rs` sólo ven la lectura de la variable. Lo probaría un test de `binary.rs` con un hook bloqueado y un override chico, que termine antes de `HOOK_DEADLINE`.
- **CRITICAL (`change-reviewer`). Es falso que ningún test de `binary.rs` trate del plazo del hook.** Cuatro tests `#[cfg(unix)]` corren `clawg hook` sin `hook_in` y dependen de que el plazo corte una lectura bloqueada: `binary.rs:3364`, `:3399`, `:3435` y `:3471`. La variable tiene que fijarse sólo en `hook_in`, nunca en el `Sandbox`.
- **WARNING. H13 enuncia tres hechos en un criterio.**
- **WARNING. `CLAWG_TEST_HOOK_DEADLINE_MS` tiene que documentarse** en `docs/reference/testing.md:11`, junto a los otros overrides de `testing`, y la cerca no lo permite.
- **WARNING. La confirmación de «still held» de H12 no nombra su comando.**
- **WARNING. `worker.rs:1444-1446` y `:4524` también esperan 500 ms** y no están en H2b.
- **SUGGESTION.** La línea de `api.rs` es la 1105, no la 1104. El bucle de H12 es caro: anotar su duración.
