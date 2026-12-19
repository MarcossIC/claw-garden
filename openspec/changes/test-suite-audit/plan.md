# test-suite-audit — Plan

Corre en: local (Windows, `target-test`) · Necesita a la persona: no; lo que queda fuera de alcance se le presenta al cerrar

## Problema

La suite (`cargo test --workspace`) pasa entera en local: la línea base de esta rama, con `target-test` recién limpio, terminó con código 0 en 299 s. Pero tiene tests que fallan a veces, tests que no pueden fallar y restos que las reglas del repositorio prohíben.

**Tests que fallaron en el CI y nadie volvió a tocar.** Se sacaron de `gh run view --log-failed` de las corridas fallidas de `develop` y de ramas. En cada caso, `git log <sha>..develop -G<nombre>` no muestra ningún cambio posterior al test, y los commits siguientes pasaron:

- `memory::store::db::tests::a_database_from_the_previous_version_opens_with_its_imports_as_they_were`, `memory::store::backup::tests::a_failed_snapshot_leaves_no_file_behind` y cuatro tests de `eval_api::tests` (corridas 46402451553, 44580908568 y 44542309119, Windows) fallaron con «the test directory … is still held … (os error 32)» (`crates/clawg-core/src/test_dir.rs:51-67`). Los tres son posteriores a `e520b228` y `0ff19a7d`, que cerraban los stores. Los tests ya cierran su store antes de terminar (`backup.rs:1240`, `eval_api.rs:2835`): el código no muestra quién retiene el archivo durante los 5 s que espera `TestDir` (100 intentos de 50 ms, `test_dir.rs:24`).
- `binary::a_review_saves_its_report_in_the_project` (corrida 48560759221, Windows) falló con «could not read …metrics.db: attempt to write a readonly database». El lector ya espera 5 s a que el journal del escritor desaparezca (`crates/clawg-core/src/metrics/store.rs:36`, `:182-192`), y el test espera a que el daemon salga (`crates/clawg-cli/tests/binary.rs:313-322`). Es el mismo síntoma que el anterior: un archivo que en Windows sigue abierto más de lo que se espera.
- `a_stop_hook_blocks_once_and_exits_0` (corridas 45176544005 y 45170190724, Windows) leyó un stdout vacío (`binary.rs:2081`): el proceso `clawg hook stop` no llegó a contestar dentro de `STOP_DEADLINE`, 3 s (`crates/clawg-cli/src/hook.rs:49`).
- `mcp::server::tests::a_daemon_stopped_mid_session_is_reported_without_starting_one` (corrida 48293811801, Linux), `a_killed_daemon_leaves_its_run_not_stopped` (41617278796, Windows) y `a_merge_waits_for_the_saves_of_its_projects` (41253982477, Windows).
- `hook::tests::session_start_in_a_declared_subfolder_reads_its_project` falló una vez en local durante la suite completa (2026-10-29) y pasó aislado 5 de 5.

**Plazos de producción dentro de tests que no tratan del plazo.** Los tests de `hook.rs` llaman a `respond` con la constante de producción (`hook.rs:1163-2895`, 50 llamadas): `HOOK_DEADLINE` de 3 s (`hook.rs:35`), `SESSION_END_DEADLINE` de 1 s (`:39`) y `POST_TOOL_DEADLINE` de 300 ms (`:44`, usado por el helper `after` en `:2300-2302`). Con la suite corriendo en paralelo, un plazo vencido no se ve como tal: `respond` devuelve `None`, el helper de `:1201` lo convierte en `""` con `unwrap_or_default()` y el test falla en una aserción de contenido. El propio código documenta una lectura de 785 ms con la máquina cargada (`hook.rs:80-85`), más del doble de los 300 ms de los tests de `after`. Los tests de `api.rs` esperan las filas 2 s como mucho (`crates/clawg-cli/tests/api.rs:428-438`). En clawg-core, `drain_worker` (`crates/clawg-core/src/memory/ingest/worker.rs:1274-1280`), que usan 29 tests, le da 500 ms al worker para vaciarse y salir.

**Tests que dependen de la hora a la que corren.** rag-eval pone la fecha UTC en el nombre del archivo de resultados al correr (`crates/clawg-eval/src/bin/rag-eval/main.rs:593`), y los tests la vuelven a calcular después para encontrarlo (`main.rs:2532`, `:2665`, `:2898`, `:2998`, `:3139`, `:3254`, `:3383`, `:3470`, `:3505`). Una corrida que cruza la medianoche UTC no encuentra su archivo. `prompt_builder::tests::a_context_without_a_query_or_pairs_is_the_same_as_before` (`crates/clawg-core/src/memory/retrieval/prompt_builder.rs:4025-4034`) siembra con la hora actual y calcula «hoy» con otra lectura del reloj. `clock::tests::now_reads_a_plausible_present_instant` (`clock.rs:146-152`) exige que dos lecturas de `SystemTime` estén a menos de 100 ms, y ese reloj puede saltar hacia atrás o quedar parado más que eso con la máquina cargada.

**Tests que no pueden fallar o que prueban lo que ya garantiza el compilador.** Verificados leyendo cada uno:

- `memory::retrieval::access::tests::flush_db_error_does_not_panic_worker` (`crates/clawg-core/src/memory/retrieval/access.rs:566-590`) no tiene ninguna aserción, y `record` descarta el error de envío.
- `idempotent_migrations_second_open` (`crates/clawg-core/src/memory/store/db.rs:3045-3061`) abre dos bases en memoria distintas, así que ninguna migración corre dos veces.
- `ensure_vec0_idempotent` (`db.rs:2569-2575`) no tiene ninguna aserción.
- `memory_event_is_send` (`crates/clawg-core/src/memory/domain/events.rs:164-168`) repite el `const _` de `:150-156`. `memory_source_is_copy_and_clone` (`:191-196`) y `memory_source_exhaustive_match` (`:198-208`) sólo compilan.
- `memory_event_fields_round_trip` (`events.rs:170-189`) arma un struct y lee dos de sus campos.
- `sender_dropped_does_not_panic` (`events.rs:322`) termina en `let _ = result`.
- `from_sql_accepts_a_negative_integer` (`crates/clawg-core/src/memory/domain/clock.rs:154-158`) sólo mira `is_ok()`.
- `search_honours_and_caps_the_limit` (`api.rs:1392-1420`) manda `limit: 100_000` y sólo mira el 200, no cuántos hits vuelven.

**Tests que se rompen sin que cambie el comportamiento.** El conteo de migraciones está escrito como `35` en `db.rs:838` y `:3060`, así que cada migración nueva edita tests que no tratan de ella, aunque `backup::latest_known()` existe (`crates/clawg-core/src/memory/store/backup.rs:67`). Dos tests fijan mensajes de terceros: `cannot VACUUM from within a transaction` de SQLite en `backup.rs:1273`, y `attempt to write a readonly database` en `crates/clawg-core/src/metrics/store.rs:905`.

**Basura que las reglas prohíben.** `.claude/CLAUDE.md` y `openspec/config.yaml` dicen que el código y los tests no nombran planes, y que un test no deja nada en el temp del sistema:

- Etiquetas de plan en tests: `WAL-1` … `WAL-4`, además fuera de orden, en `db.rs:2989`, `:3003`, `:3017` y `:3031`. «the plan D2 and D3 describe» en `crates/clawg-core/src/memory/embedding/chunker/token_splitter.rs:437` y «where D3 says» en `:475`.
- Un conteo de tests escrito en un comentario: «all 801 tests green» en `db.rs:683` y `crates/clawg-core/src/memory/revision/contradiction.rs:717`.
- Archivos en el temp del sistema que un test que falla deja atrás, porque el borrado es la última línea, después de las aserciones o de un `expect`:
  - `crates/clawg-eval/src/bin/rag-eval/golden.rs:817-887`, aunque rag-eval tiene `test_temp::TempPath`, que borra en `Drop`;
  - `crates/clawg-eval/src/bin/revision-eval/run.rs`, `store.rs:811-822` y `main.rs:639-652`, con `scratch_dir()` (`run.rs:126-128`) y un `remove_dir_all` al final;
  - `crates/clawg-core/src/memory/ingest/worker.rs:3913`, `unique_temp_dir`, que además usa `remove_dir_all(..).ok()`;
  - `crates/clawg-core/src/eval_api.rs:2385-2402`.

**Un test de minuto entero.** `revision-eval::tests::a_result_header_names_the_model_contract_and_the_set_hash` (`crates/clawg-eval/src/bin/revision-eval/main.rs:681-708`) pasa de 60 s en la línea base, y su binario tarda 66,8 s, cuando el resto de sus 122 tests suma segundos. Corre todo `data/revision-chains.json` contra todas las specs de `openspec/specs/` como distractores (`:683-684`) sólo para mirar seis campos de la cabecera del resultado.

## Objetivo y fuera de alcance

**Objetivo.** Una suite en la que un rojo signifique un bug:

- ningún test que no trate de un plazo depende de que un plazo de producción alcance con la máquina cargada;
- ningún test pasa sin poder fallar;
- ningún test se rompe por un cambio que no toca lo que prueba;
- ningún test deja archivos en el temp del sistema;
- ningún test ni comentario nombra un plan.

Sirve a todos los objetivos del producto por igual (se marca el 1): la suite es lo que protege la base de la persona en cada cambio.

**Fuera de alcance**, aunque la auditoría lo encontró:

- **Código de producción que existe sólo para los tests.** `ReembedMode::Normalize` y `ReembedRow.existing` en `crates/clawg-core/src/memory/upkeep/maintenance.rs:508-760` toca el re-embebido de las memorias guardadas. Los espías `#[cfg(test)] READS` de `crates/clawg-core/src/memory/embedding/model_download.rs:869-1081` tocan la descarga del modelo. Sacarlos cambia código de producción en caminos de datos guardados y pide su propio cambio.
- **Los tests `#[ignore]` que ningún CI corre**: 15, todos con su motivo. Entre ellos, el único guardián bit a bit de los vectores de E5 (`crates/clawg-core/tests/e5_golden.rs:320`). Correrlos en el CI pide descargar el modelo real allí.
- **Los tests que fijan valores documentados o de configuración** (`the_caps_are_the_documented_ones`, `relevance_ratio_pins_the_shipped_value` y similares). Cada uno está escrito como tripwire deliberado de un valor que la documentación o el contrato publican.
- **`tests/conventions.rs`** entero, incluido `the_readme_documents_the_install_and_update_path`: es el mecanismo del repositorio para volver checks las correcciones (`.claude/skills/change-workflow/SKILL.md`, «Corrections become checks»).
- **Tiempos medidos con el reloj real en tests de clawg-core** que dependen de la carga y tienen margen amplio: la razón de 25× de `search.rs:3761-3810`, que su propio comentario mantiene como segunda señal; `import.rs:5058` (`worst < 300 ms`); `conn_probe.rs:84-88`; `search.rs:5262-5290`; los `ticks >= 5` de `model_download.rs:1839-1866`; y la espera de 1 s de `git` (`crates/clawg-core/src/memory/projects/identity.rs:277`). Ninguno falló en el CI, y arreglarlos bien pide un gate o un plazo inyectable en código de producción.
- **El `set_var` sin deshacer de `crates/clawg-core/src/build_info.rs:363-388`.** Ningún otro test lee esas variables hoy.
- **Un plazo propio para el proceso `clawg hook` en los tests de punta a punta.** El crate `clawg-cli` no tiene un feature `testing` que permita bajar un plazo sólo en los tests, y crear uno es un mecanismo nuevo.

## Hecho

- **H1.** Dado un test de `hook.rs` que no prueba un plazo, cuando llama a `respond`, `respond_with_run`, `respond_and_record`, `respond_reading`, `start_run` o `after`, entonces MUST pasarle un plazo de test de 30 s, nunca `HOOK_DEADLINE`, `SESSION_END_DEADLINE` ni `POST_TOOL_DEADLINE`. Los que prueban un plazo MUST conservar la constante. Lo prueba un caso nuevo en `crates/clawg-cli/tests/conventions.rs` que lista las llamadas con constante de producción en `hook.rs` y las compara con una lista cerrada de los tests de plazo.
- **H2.** Dado `api.rs`, cuando un test espera filas, entonces MUST esperar hasta 30 s. Lo prueba `wait_for_rows`. `worker.rs::drain_worker` MUST esperar al worker hasta 30 s, y sigue fallando si el worker no sale o entra en pánico.
- **H2b.** Dado un test de rag-eval que lee su archivo de resultados, entonces MUST encontrarlo por su sufijo en `out_dir`, sin recalcular la fecha. `prompt_builder.rs::a_context_without_a_query_or_pairs_is_the_same_as_before` MUST sacar la fecha esperada de la misma lectura del reloj con la que siembra, o aceptar la de antes y la de después de sembrar. `clock.rs::now_reads_a_plausible_present_instant` deja de exigir la distancia entre dos lecturas, y conserva la de un instante posterior a 2020.
- **H3.** Dado un flush que falla, entonces el test MUST afirmar algo observable que falle si el worker de accesos muere: un acceso registrado después llega a `access_count`. Lo prueba `access.rs::flush_db_error_does_not_panic_worker`, renombrado a `a_failed_flush_leaves_the_worker_flushing`, y MUST fallar con un worker que sale ante el primer error.
- **H4.** Dado un store abierto, cuando las migraciones corren otra vez sobre la misma conexión, entonces el historial MUST quedar igual. Lo prueba `db.rs::idempotent_migrations_second_open`.
- **H5.** Dado un número de migraciones, entonces los tests MUST compararlo con `backup::latest_known()`, nunca con un literal. Lo prueban `db.rs:838` y `db.rs:3060`.
- **H6.** Dado un error de SQLite, entonces los tests de `backup.rs:1273` y `metrics/store.rs:905` MUST comparar su `rusqlite::ErrorCode` o su variante, no el texto de SQLite.
- **H7.** Dado `limit: 100_000` sobre 3 filas, cuando se busca, entonces MUST volver 200 con 3 hits. Lo prueba `api.rs::search_honours_and_caps_the_limit`.
- **H8.** `clock.rs::from_sql_accepts_a_negative_integer` MUST comparar con `TimestampMs::from_unix_millis(-1)`, y `events.rs::sender_dropped_does_not_panic` MUST afirmar `is_err()`.
- **H9.** Se quita la aserción de distancia de `clock.rs::now_reads_a_plausible_present_instant` (H2b). Se borran `events.rs::memory_event_is_send`, `memory_source_is_copy_and_clone`, `memory_source_exhaustive_match` y `memory_event_fields_round_trip`, y `db.rs::ensure_vec0_idempotent`: lo que prueban lo garantiza el compilador o no lo prueban. Ningún otro test se borra sin quedar listado aquí.
- **H10.** Ningún test ni comentario de `crates/` nombra una etiqueta de plan (`WAL-N`, `D2`, `D3`) ni un conteo de tests. Lo prueba un caso nuevo en `tests/conventions.rs`.
- **H11.** Dado un test que falla, entonces no MUST quedar nada suyo en el temp del sistema: `golden.rs`, `revision-eval`, `worker.rs` y `eval_api.rs` toman sus directorios de un guardián que borra en `Drop` (`TempPath` en rag-eval, uno igual en revision-eval, `test_dir()` en clawg-core).
- **H12.** `revision-eval::a_result_header_names_the_model_contract_and_the_set_hash` MUST correr sobre un set y unos distractores chicos armados en el test, sin leer `openspec/specs/`, y MUST seguir mirando los seis campos de la cabecera.
- **H13.** Dado el CI de Windows, los flakes de «still held» y «readonly database» MUST quedar reproducidos bajo carga y arreglados en su causa, o anotados bajo `Registro` como no reproducidos, con lo que se intentó. Nunca se arreglan subiendo una espera.
- Nada cambia fuera de: los módulos `#[cfg(test)]` y los archivos `tests/` de los tres crates, `crates/clawg-eval/src/bin/revision-eval/run.rs` (sólo el guardián de directorio de los tests) y `docs/reference/testing.md`.
- Ningún test se afloja: cada uno de los cambiados MUST seguir fallando ante el bug que dice atrapar. La única excepción es la lista cerrada de H9.

## Decisión

**El plazo de los tests de hooks.** Se elige un plazo de test de 30 s, pasado explícitamente por los tests que no tratan del plazo. Alternativas descartadas:

- **Subir las constantes de producción.** Cambia lo que el cliente ve y rompe lo que los plazos protegen: el hook terminando antes de que Claude Code lo cancele.
- **Leer el plazo de una variable de entorno.** Es un camino de producción sólo para tests, lo que «Contaminar producción por los tests» prohíbe.
- **Correr los tests de hooks en serie.** Baja la carga, pero no la quita: el CI de Windows carga la máquina igual con otros binarios.

**Los flakes de archivos retenidos en Windows.** Se reproducen primero. Sin una reproducción no se sabe si el handle es de clawg (un hilo de conexión que cierra tarde) o de fuera (el antivirus del runner), y una espera más larga sólo esconde el primer caso.

## Pasos

Un paso, un commit, comprobado con los tests de los archivos que cambia.

1. `hook.rs`: plazo de test de 30 s para los tests que no tratan del plazo, y el caso de convención que lo vigila (H1). El caso se ve fallar primero contra el código de hoy.
2. Esperas cortas: `wait_for_rows` y `drain_worker` hasta 30 s (H2).
3. Tests que dependen de la hora (H2b). El de rag-eval se ve fallar primero con una fecha distinta escrita a mano en el nombre.
4. Aserciones débiles (H3, H4, H7, H8). Cada test se ve fallar primero contra un bug sembrado a mano y descartado, por ejemplo un worker que sale ante el primer error.
5. Borrado de la lista cerrada de H9.
6. Literales frágiles (H5, H6).
7. Etiquetas de plan y conteos de tests (H10), con su caso de convención, que se ve fallar primero.
8. Temporales con guardián (H11).
9. El test lento de revision-eval (H12).
10. Reproducir bajo carga los flakes de Windows (H13): cada test 30 veces, con otra corrida de la suite de clawg-core al lado. Se arreglan si se reproducen.

## Registro

## Verificación
