# review-memory — Plan

Corre en: local · Necesita a la persona: para aprobar el plan, y para mirar en prod los informes guardados después de publicar

## Problema

`clawg review` debería revisar a ciegas: `change-reviewer.md` describe un revisor que «knowing nothing of the session that wrote it». Hoy el revisor puede leer la memoria del perfil, que guarda las decisiones, los resúmenes y el razonamiento de esas sesiones:

- `mcp.json` le registra el puente del perfil (`crates/clawg-cli/src/review.rs:156-171`, escrito en `:311`).
- `cli-config.json` le permite las seis herramientas que leen (`READ_TOOLS` en `review.rs:43`, permitidas en `:180-185`).

Y las usa. En prod, del 2026-11-26 al 2026-11-29 (`clawg metrics sessions --by agent --profile prod`), las 11 sesiones de `cursor-review` llamaron 4 veces a `recall_context`, 6 a `search_memory`, 6 a `read_memory` y 4 a `search_project`.

Al revés, lo que encuentra el revisor no queda en la memoria. El informe sólo se imprime (`review.rs:346`), y ninguna sesión de `cursor-review` guardó nada (`saves: {}` en esas métricas). Una sesión siguiente no puede saber qué señaló una revisión anterior.

El modelo y los tokens ya se registran: `end_session_with` en `review.rs:342-343` y RV3 de `openspec/specs/review/spec.md`. Con ellos ya se puede calcular el precio, así que eso no cambia.

## Objetivo y fuera de alcance

Sirve al objetivo 4, por el flujo de revisión. El revisor revisa sin la memoria y su informe queda en clawg, marcado como hallazgos sin verificar.

Cambia:

1. El revisor no recibe ningún servidor de clawg. `mcp.json` queda sin servidores, y `cli-config.json` no permite ninguna herramienta MCP.
2. Al terminar una corrida `completed` con informe, `clawg review` guarda el informe como una memoria del agente `--agent`, en el proyecto de la carpeta. Lo guarda antes de cerrar la sesión, así la memoria queda atada a esa sesión.
3. La línea final dice el id de la memoria guardada, o que no se guardó.

Fuera de alcance:

- El precio en dinero: se calcula después con el modelo y los tokens que ya se registran.
- Partir el informe en un hallazgo por memoria.
- El chat de Cursor, `clawg setup cursor` y `change-reviewer.md`.
- Los permisos de shell (`--allow`, `DENY`), `hooks.json`, el modelo, el veredicto y los argumentos del CLI, `--approve-mcps` incluido.

## Hecho

En `crates/clawg-cli/src/review.rs` (puro):

- H1. El `mcp.json` del revisor MUST tener `mcpServers` vacío → `review::tests::the_cursor_mcp_file_has_no_server` (reemplaza a `the_cursor_mcp_file_pins_the_bridge`)
- H2. El `cli-config.json` del revisor MUST NOT permitir ninguna entrada `Mcp(…)`, y MUST seguir permitiendo un `Shell(…)` por cada `--allow` y negando `DENY` → `review::tests::the_cursor_config_allows_no_memory_tool` (reemplaza a `the_cursor_config_allows_only_reading`)
- H3. La memoria del informe MUST abrir con una línea que la nombra como hallazgos sin verificar de una revisión, con su veredicto, su modelo y su sesión → `review::tests::the_saved_report_opens_with_what_it_is`
- H4. Después de esa línea, la memoria MUST decir que cada hallazgo es una sospecha hasta comprobarlo contra el código. Después MUST traer el mensaje de la revisión (qué se revisó) y el informe → `review::tests::the_saved_report_says_its_findings_are_unverified`
- H5. La memoria MUST estar en el idioma del perfil, en inglés sin preferencia → `review::tests::the_saved_report_speaks_the_profiles_language`
- H6. Una memoria que pasaría de `MAX_CONTENT_BYTES` MUST cortar el informe en el borde de un carácter y decir que se cortó → `review::tests::a_long_report_is_cut_to_fit_a_save`
- H7. La línea final MUST decir `memoria #N` (`memory #N`) cuando se guardó, y `memoria sin guardar` (`memory not saved`) cuando no → `review::tests::the_summary_line_names_the_saved_memory`

En `crates/clawg-cli/tests/binary.rs` (el binario, con el CLI de prueba):

- H8. Una revisión que termina `completed` MUST dejar en el proyecto de la carpeta una memoria `semantic_fact` del agente `cursor-review`, con importancia 3, con el informe, y contada en `saves` de la fila de su sesión → `a_review_saves_its_report_in_the_project`
- H9. Una revisión que termina con `error` MUST NOT guardar nada → `a_review_whose_cursor_fails_ends_its_session_as_error` (se le agrega la aserción)
- H10. Lo que ya se registra no cambia: sesión, modelo, tokens y veredicto → `a_review_runs_the_cursor_cli_and_records_its_session`. Se cambian sus aserciones sobre `mcp.json`: ahora piden que no haya servidor. Cambia lo esperado, no se afloja.

Además:

- No cambia nada fuera de `review.rs`, `crates/clawg-cli/src/cli.rs` (la ayuda de `clawg review`), `binary.rs`, `crates/clawg-core/src/paths.rs` (sale `test_env`, que sólo usaba el `mcp.json` del revisor), `openspec/specs/review/spec.md`, `openspec/specs/metrics/spec.md` (SU13), `docs/reference/commands.md` y `.claude/skills/change-workflow/SKILL.md`.
- No se afloja ni se borra ningún test existente, fuera de los dos que H1 y H2 reemplazan.

## Decisión

- **Quién guarda: `clawg review`, no el revisor.** Así se guarda en toda corrida y el revisor no necesita el puente, así que queda a ciegas. Se descartó darle sólo `save_memory`: depende de que el modelo guarde bien, y las instrucciones del servidor le piden buscar antes de responder.
- **Cómo se guarda: un `semantic_fact` con importancia 3, marcado como sin verificar en su primera línea.** Un hallazgo es una sospecha hasta que quien lanzó la revisión lo comprueba contra el código, y algunos resultan falsos. Con importancia baja y la marca, una sesión futura no lo toma por un bug confirmado. No lleva `topic_key`: la ronda con `--resume` revisa sólo lo que cambió, y reemplazar la primera ronda perdería sus hallazgos.
- **Ningún servidor en vez de servidor sin permisos.** Con el puente registrado y sin permisos, el revisor igual lo ve, y el puente igual arranca. Sin servidor no hay nada que ver ni que arrancar.

## Pasos

1. H1 y H2 fallan → `mcp_file` sin servidor, `config_file` sin `Mcp(…)`, y salen `READ_TOOLS`, `CursorSetup` y `clawg_core::paths::test_env`. Se ajusta H10. Commit `feat(review): review without the profile's memory`.
2. H3 a H7 fallan → `report_memory` y `summary_line` con la memoria. Commit `feat(review): write the report as an unverified memory`.
3. H8 y H9 fallan → `run` guarda con `client.save` antes de `end_session_with`. Un error al guardar queda en stderr y la salida sigue siendo 0. Commit `feat(review): save the report in the reviewed project`.
4. RV2, RV3 y RV4 de `openspec/specs/review/spec.md`, la línea de `clawg review` en `docs/reference/commands.md` y la de `clawg review` en `.claude/skills/change-workflow/SKILL.md`, que hoy dice que el revisor lee la memoria. Commit `docs(review): say the review runs blind and saves its report`.

La suite completa y los dos clippy corren una vez, en el último commit.

## Registro

- 2026-11-30: la persona aprobó el plan.
- Paso 3: `save_report` no guarda cuando la carpeta no tiene proyecto (sin `project_id` la memoria llegaría a todos los proyectos), y lo dice en stderr. RV5 lo registra.
- Paso 4: también cambió `openspec/specs/metrics/spec.md` (SU13). Decía que las llamadas del puente del revisor se cuentan en su fila, y el revisor ya no tiene puente.

## Verificación

Cierre, sobre b8016615 con `--target-dir target-test` en Windows: `cargo test --workspace --no-fail-fast` salió con 0 y pasó la suite entera; `cargo clippy --workspace --all-targets -- -D warnings` y `cargo clippy -p clawg-cli -- -D warnings`, los dos con 0.

Revisión, ronda 1: `clawg review` con `grok-4.7-high`, porque el modelo preferido estaba sin cupo. Corrió con una copia del build de test, `CLAWG_TEST_HOME` temporal y perfil `dev`, así que ya revisó a ciegas. Veredicto `WARNINGS`, H1 a H10 cumplidos. Guardó su informe como `memory #1` en ese perfil temporal: es la primera prueba del guardado con el CLI real.

- El plan no nombraba `openspec/specs/metrics/spec.md` entre los archivos que cambian. Arreglado: está en la lista de Hecho.
- La ayuda de `clawg review` (`crates/clawg-cli/src/cli.rs`) seguía diciendo que revisa con la memoria y que `--agent` es con quién lee. Arreglado, junto al comentario de `DEFAULT_AGENT`.

Pendiente en local, después de publicar una versión con el cambio:

- `clawg metrics sessions --by agent --with-reviews --profile prod` muestra cero llamadas y un save por revisión.
- `clawg memories list` muestra los informes guardados como `cursor-review`.
