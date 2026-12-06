# usage-record — Plan

Corre en: local · Necesita a la persona: para aprobar este plan y, al final, para probarlo en el perfil real

## Problema

clawg no guarda el modelo ni los tokens de una sesión de Claude Code. Al daemon sólo le llegan los ids y la causa de cada evento: el hook lee `transcript_path` (`crates/clawg-cli/src/hook.rs:116`) sin mandarlo, y no lee `model`. Sólo `clawg review` manda tokens y modelo.

Lo que sí guarda no dura ni viaja:

- `metrics.db` borra las sesiones a los 400 días (`HOURS_KEPT_MS`, `crates/clawg-core/src/metrics/store.rs:33`) y al borrar su proyecto (`crates/clawg-cli/src/daemon/api/projects.rs:287`).
- Los snapshots, `restore`, `export` e `import` sólo cubren `memory.db` (`Reason`, `crates/clawg-core/src/memory/store/backup.rs:129`; `Line`, `crates/clawg-core/src/memory/portability/format.rs:183`).
- Las horas son de sesión abierta y se suman aunque las sesiones se solapen: un día de 14 h 42 min da 44,4 h.

Los transcripts de Claude Code (`<config>/projects/*/<sesión>.jsonl` y `<sesión>/subagents/*.jsonl`) ya traen todo. Medido el 2026-12-03 sobre los archivos tocados en 14 días:

| Qué | Resultado |
|---|---|
| Archivos | 328, 544 MB, el mayor de 13 MB |
| Líneas de respuesta con `usage` | 28.702, todas con modelo, `cwd`, `message.id` y los cuatro conteos |
| Respuestas distintas, por `message.id` | 12.118 |
| `message.id` en más de un archivo | 29 |
| `output_tokens` distinto entre las líneas de un id | 0 |
| Versiones de Claude Code | 8 (2.1.329 a 2.1.336), los mismos cuatro conteos |
| Salida que ponen los subagentes | 31 % |

La documentación de Claude Code dice que ese formato es interno y cambia entre versiones, y que los archivos se borran a los 30 días por defecto.

## Objetivo y fuera de alcance

Sirve al objetivo 4: un registro de uso central, que reciba a cualquier agente y que siga existiendo al cambiar de agente, de consola o de máquina. clawg lo copia a un archivo propio; después no depende de los del cliente.

Fuera de alcance:

- Ninguna pantalla ni dibujo: el registro y un reporte en JSON.
- Ninguna escritura en la configuración del cliente. La telemetría oficial de Claude Code no se enciende.
- Sincronizar máquinas solo: se lleva un archivo de una a otra.
- Los tokens de las sesiones de Cursor en el editor, que sus hooks no dan según lo revisado: quedan sin dato.
- `memory.db`, su esquema, `clawg metrics sessions` y lo que ve el modelo no cambian.

## Hecho

Leer (`crates/clawg-core/src/usage/claude_code.rs`, puro):

- H1. Dadas varias líneas con el mismo `message.id`, cuando se leen, entonces MUST contar una respuesta → `claude_code::tests::one_message_is_one_response`
- H2. Dado un `message.id` en dos archivos, entonces MUST contar una respuesta → `usage/store.rs::tests::a_response_in_two_files_is_stored_once`
- H3. Dada una línea de subagente, entonces la respuesta MUST quedar marcada como de subagente → `claude_code::tests::a_subagent_response_is_marked`
- H4. Dado un conteo que falta, entonces MUST quedar sin dato, nunca 0 → `claude_code::tests::a_missing_count_is_unknown`
- H5. Dada una línea de respuesta que no se entiende, entonces MUST contarse como no reconocida, con la versión del cliente → `claude_code::tests::an_unread_response_is_counted_by_client_version`
- H6. Dada una llamada `mcp__clawg__*`, entonces MUST guardarse su herramienta → `claude_code::tests::a_clawg_call_keeps_its_tool`
- H7. Dada esa llamada, entonces MUST guardarse el tamaño de su pedido y de su respuesta, no su texto → `claude_code::tests::a_clawg_call_keeps_sizes_and_no_text`

Guardar (`usage.db`, `crates/clawg-core/src/usage/store.rs`):

- H8. Dada una respuesta, entonces MUST guardarse con hora, agente, modelo, proyecto, sesión, máquina y los tokens de entrada, salida, caché leída, caché escrita y razonamiento → `store::tests::a_response_keeps_its_facts`
- H9. Dado cualquier paso del tiempo, entonces ninguna fila MUST borrarse → `store::tests::nothing_is_dropped_by_age`
- H10. Dado un proyecto unido a otro, entonces sus filas MUST pasar al que queda → `store::tests::a_merge_moves_the_rows`
- H11. Dado un proyecto borrado, entonces sus filas MUST quedar sin proyecto → `store::tests::a_delete_keeps_the_rows_without_their_project`
- H12. Dado un `usage.db` de una versión más nueva, entonces MUST rechazarse sin tocarlo → `store::tests::a_newer_file_is_refused_untouched`
- H13. Dado un `usage.db` dañado, entonces MUST apartarse y crearse otro → `store::tests::a_damaged_file_is_set_aside`
- H14. Dada una máquina nueva, entonces MUST tener un id al azar, sin su nombre ni el del usuario → `store::tests::a_machine_id_names_nobody`
- H15. Ningún texto, ruta, `cwd` ni usuario MUST llegar a `usage.db` → `crates/clawg-cli/tests/api.rs::no_text_path_or_user_reaches_the_usage_record`

Trabajar en segundo plano (`crates/clawg-cli/src/daemon/usage.rs`):

- H16. Dado un archivo ya leído, cuando crece, entonces MUST leerse sólo lo nuevo → `usage::tests::a_pass_reads_only_what_is_new`
- H17. Dada una última línea a medio escribir, entonces MUST esperar a la pasada siguiente → `usage::tests::a_half_written_line_waits`
- H18. Dado un archivo que se achicó, entonces MUST leerse entero sin duplicar → `usage::tests::a_shrunk_file_is_read_again`
- H19. Dado un historial grande, entonces cada pasada MUST leer a lo sumo 32 MB → `usage::tests::a_pass_stops_at_its_limit`
- H20. Dado el apagado del daemon, entonces la pasada MUST terminar sin dejar media escritura → `usage::tests::a_stop_leaves_no_half_pass`
- H21. Dado un `cwd` de un proyecto que clawg no conoce, entonces la fila MUST quedar sin proyecto y no registrar ninguno → `usage::tests::an_unknown_folder_registers_no_project`
- H22. Dado `CLAWG_METRICS=off`, entonces `usage.db` MUST NOT crearse → `crates/clawg-cli/tests/binary.rs::usage_is_off_with_metrics`
- H23. Dada una revisión de `clawg review`, entonces sus tokens y su modelo MUST quedar en el registro → `binary.rs::a_review_is_in_the_usage_record`

Medir el tiempo:

- H24. Dados dos eventos a 5 minutos o menos, entonces el tiempo entre ellos MUST contar como activo → `usage/report.rs::tests::a_short_gap_is_active`
- H25. Dados dos eventos a más de 5 minutos, entonces ese hueco MUST NOT contar → `report::tests::a_long_gap_is_idle`
- H26. Dadas dos sesiones a la vez, entonces su tiempo MUST contarse una vez en el total → `report::tests::overlapping_sessions_count_once`
- H27. Dada una sesión que cruza la medianoche, entonces el tiempo MUST ir a cada día local → `report::tests::time_is_split_at_midnight`

Leer el registro y moverlo:

- H28. `clawg usage [--by day|hour|weekday|model|agent|project|machine|session] [--since] [--profile]` MUST dar en JSON respuestas, tokens por tipo, tiempo activo y no reconocidas, sin el daemon → `binary.rs::the_usage_report_reads_the_file_without_a_daemon`
- H29. Lo que no tiene dato MUST salir como `null` y con su cantidad de respuestas → `report::tests::unknown_counts_are_null`
- H30. Los tokens de clawg MUST salir como estimados (caracteres entre 4) → `report::tests::clawg_tokens_are_marked_as_estimates`
- H31. Dado un `clawg usage export` y su `import` en otro perfil, entonces MUST dar el mismo reporte → `binary.rs::usage_travels_to_another_profile`
- H32. Importar dos veces MUST NOT agregar filas → `binary.rs::importing_usage_twice_adds_nothing`
- H33. Cuando `clawg backup` escribe una copia, MUST escribir también la de `usage.db` → `binary.rs::a_backup_holds_the_usage_record`
- H34. `clawg restore` MUST NOT tocar `usage.db` → `binary.rs::a_restore_leaves_the_usage_record`
- H35. `clawg usage import` de una copia `usage-*.db` MUST sumar lo que falta → `binary.rs::a_usage_snapshot_is_imported`
- H36. Si hay líneas no reconocidas en la última pasada, `clawg doctor` MUST avisarlo con la versión del cliente → `binary.rs::doctor_warns_of_unread_responses`

- No se afloja ni se borra ningún test existente.
- No cambia nada fuera de `crates/clawg-core/src/usage/`, los puntos de enganche del daemon (`serve.rs`, los sucesos de proyecto y el cierre de sesión), `clawg-cli` (`cli.rs`, `main.rs`, `usage.rs`, `backup.rs`, `doctor/`), `README.md`, `docs/reference/`, `openspec/specs/usage/`, `openspec/ROADMAP.md`, las dependencias sin cambios y la versión.

## Medición

Con los transcripts reales, en release, sobre un perfil de prueba. Umbrales fijados antes de medir:

| Qué | Umbral |
|---|---|
| Pasada sin cambios, con al menos 440 archivos | menos de 500 ms |
| Memoria privada del daemon durante la primera lectura, sobre la de antes | menos de 64 MB |
| Búsquedas mientras lee, p95 | no más de 20 % peor |
| Respuestas contra una cuenta independiente por `message.id` | iguales |

## Decisión

| Enfoque | A favor | En contra |
|---|---|---|
| **Archivo propio `usage.db` (elegido)** | Un clawg anterior lo ignora; se puede guardar para siempre | Hay que agregarlo a las copias |
| Tablas en `memory.db` | Las copias ya las cubren | Un clawg anterior rechaza el archivo entero de memorias |
| Más tablas en `metrics.db` | Menos código | Su esquema 4 lo rechaza un clawg anterior; borra a los 400 días |

| Fuente | A favor | En contra |
|---|---|---|
| **Leer los transcripts (elegida)** | No cambia la configuración; recupera lo que todavía existe | El formato puede cambiar: por eso H5 y H36 |
| Telemetría oficial | Más estable | Hay que encenderla; no recupera el pasado |
| Terminal propia | Ninguno encontrado | No hay un canal documentado de uso |

Otras decisiones:

- **El umbral de 5 minutos se aplica al leer, no al guardar.** Se guardan los minutos con actividad; si el umbral cambia, no hay que volver a medir.
- **Borrar un proyecto conserva su uso, sin el id del proyecto.** El registro es de la persona y no debe perderse; lo que se pierde es a qué proyecto pertenecía.
- **Los archivos de origen se guardan como id de sesión y de subagente**, no como ruta.

## Datos y vuelta atrás

`usage.db` es nuevo y nada de lo existente cambia de formato. Para volver a un clawg anterior alcanza con instalarlo: no abre `usage.db`. Si además se quiere borrar el registro, se borra ese archivo; se pierde lo que ya no esté en los transcripts. El esquema nace en la versión 1, con un test que siembra la 1 cuando exista la 2.

La primera lectura sólo alcanza lo que el cliente no borró todavía.

## Pasos

1. Tests H1 a H7 → lector puro de transcripts.
2. Tests H8 a H14 → `usage.db`.
3. Tests H15 a H21 → la pasada del daemon, con límite, y su cierre. Acá se puede probar con los transcripts reales y la tabla de Medición.
4. Tests H22, H23 → `CLAWG_METRICS=off` y `clawg review`.
5. Tests H24 a H30 → el reporte.
6. Tests H31, H32, H35 → exportar e importar.
7. Tests H33, H34, H36 → copias y `doctor`.
8. `openspec/specs/usage/spec.md`, `docs/reference/`, `README.md` (la promesa de que no se guarda nada que identifique a la persona, con el id de máquina al azar).

Cada paso es un commit con sus tests; al terminar cada uno, `Registro` dice dónde quedó.

## Registro

- Plan aprobado por la persona el 2026-12-04.
- Un commit por paso; los arreglos de la revisión van en commits aparte.
- `is_unreadable`, `set_aside_path` y `create_private` de
  `metrics/store.rs` pasan a `pub(crate)` para que `usage.db` aparte y cree
  su archivo como `metrics.db`.
- `SessionRegistry::who` dice el agente y el proyecto de una sesión antes de
  olvidarla, para la fila de una corrida de `clawg review`.
- El tiempo activo se calcula al leer, con las horas de las respuestas, en
  lugar de guardar los minutos con actividad: el umbral de 5 minutos sigue
  aplicándose al leer y no se pierde nada.
- Hasta dónde se leyó cada archivo se guarda por agente, sesión y
  subagente. Dos transcripts con la misma sesión en carpetas distintas
  comparten ese punto (límite en `specs/usage`).
- La fila de una corrida de `clawg review` tiene por id el de su sesión y la
  hora en que terminó, para que cada ronda de una revisión reanudada quede.
  Guarda los conteos tal como los informa la revisión, que da 0 por uno que
  Cursor no dio.
- El razonamiento de Claude Code queda siempre sin dato: sus transcripts no
  lo escriben.
- `clawg backup` sale con 1 si no pudo copiar `usage.db`, salvo cuando el
  registro es de un esquema más nuevo: ahí lo dice en stderr y sale con 0.
  La ruta de la copia va a stderr porque stdout sigue siendo sólo la del
  store.
- Con `CLAWG_METRICS=off`, `clawg usage import` escribe igual: la persona lo
  pidió.
- Una subcarpeta declarada no se distingue del repositorio (límite en
  `specs/usage`).
- Verificación en Windows, 2026-12-04: cinco commits sobre `d8944c0f`, de
  `6a03a0d9` a `e90f3b91`, con lo que mostró la suite en Windows y la
  segunda revisión (abajo).
- Una pasada que no leyó nada no reemplaza a la última: así el aviso de
  `doctor` dura hasta lo próximo que se lea. U6 lo dice ahora.
- La persona eligió dejar como límite la carrera entre la pasada y una unión
  o un borrado, y que deshacer un borrado o una unión devuelva el uso en un
  cambio aparte, [usage-undo](../2026-12-06-usage-undo/plan.md) (154).

## Verificación

### Lo que se corrió

- En Linux, `cargo test --workspace` y
  `cargo clippy --workspace --all-targets -- -D warnings`, sobre `fb90fd7`:
  salida 0 los dos. Sin acceso a `cdn.pyke.io`, `ort-sys` se enlazó contra
  la `libonnxruntime` de la rueda de PyPI con `ORT_LIB_LOCATION` y
  `ORT_PREFER_DYNAMIC_LINK`.
- Los transcripts de prueba son JSONL escritos por los tests, con el
  embedder falso; ninguno real.
- Mutación: con el presupuesto cobrando sólo las líneas enteras falla
  `a_line_that_does_not_fit_spends_what_was_read`.

### Revisión

Sin el CLI de Cursor en la nube, revisó `change-reviewer` en lugar de
`clawg review`.

| Hallazgo | Ronda | Qué se hizo |
|---|---|---|
| C1: cada ronda de una revisión reanudada después de la primera perdía sus tokens | 1 | id por sesión y hora; `every_round_of_a_review_is_in_the_usage_record` |
| El presupuesto cobraba lo consumido, no lo leído | 1 | cobra lo leído; `a_line_that_does_not_fit_spends_what_was_read` |
| El agente de una corrida no pasaba por `plain_id` | 1 | queda `other`; `an_agent_that_is_not_an_id_is_kept_as_other` |
| El README prometía que ninguna carpeta llega al registro | 1 | dice que el id de un proyecto empieza por el nombre de su carpeta |
| `usage import` escribe con `CLAWG_METRICS=off`, contra U7 | 1 | U7 dice que la regla es del daemon |
| Ceros de la revisión contra U2 | 1 | U2 dice que una revisión guarda lo que informa |
| H8 no guardaba un razonamiento | 1 | el test guarda `Some(7)` |
| `--since` sin test | 1 | `the_usage_report_reads_the_file_without_a_daemon` lo usa |
| `backup` salía con 1 ante un esquema más nuevo | 1 | sale con 0 y lo dice; `a_usage_record_of_a_newer_clawg_does_not_stop_a_backup` |
| Subcarpetas declaradas ignoradas | 1 | límite en U5 |
| Unión y borrado sin test a través del daemon | 1 | sólo en el store; queda así |
| Sugerencias S1 a S8 | 1 | sin cambios |

### En Windows

- `cargo test --workspace` y
  `cargo clippy --workspace --all-targets -- -D warnings` con
  `--target-dir target-test`, sobre `d8944c0f` y otra vez sobre `e90f3b91`:
  salida 0 los dos, las dos veces.
- Sobre `d8944c0f`, la suite dejaba diez carpetas con un `usage.db` en el
  temp del sistema. Eran los tests de `Fixture` en `daemon/usage.rs`, porque
  la carpeta temporal se borraba antes de cerrar la base, y Windows no borra
  un archivo abierto. Lo arregla `6a03a0d9`. Sobre `e90f3b91` no queda
  ninguna.

### Medición

Con los transcripts de Claude Code de esta máquina: 781 archivos, 1,7 GB.

| Qué | Umbral | Resultado |
|---|---|---|
| Pasada sin cambios, con al menos 440 archivos | menos de 500 ms | 65 a 72 ms en debug, con 781 archivos |
| Memoria privada del daemon durante la primera lectura, sobre la de antes | menos de 64 MB | +24,9 MiB (62,2 a 87,1 MiB de pico) |
| Búsquedas mientras lee, p95 | no más de 20 % peor | `search` +0,4 %, `search_during_save_100` +0,3 %, `search_during_backup` −10 %: `no change` en los tres |
| Respuestas contra una cuenta independiente por `message.id` | iguales | 30.166 y 30.166: los mismos ids y el mismo `output_tokens` en cada una |

- La cuenta y la pasada sin cambios salieron de un test temporal que corrió
  `pass_with` sobre los transcripts reales, con un `usage.db` aparte, y que
  se borró. La cuenta independiente es un script de Python que lee cada
  línea `assistant` con `usage`.
- La primera lectura tomó 51 pasadas de 32 MB, de 0,5 a 1,3 s cada una en
  debug: con una pasada por minuto, el daemon se pone al día en unos 51
  minutos.
- La memoria y el p95 salen del banco del daemon (`perf_bench`), en release
  y con el embedder falso. Corrió dos veces: sin transcripts (`usage-base`) y
  con `CLAUDE_CONFIG_DIR` en los de esta máquina (`usage-real`), y las dos se
  compararon con `perf-bench diff`. Los resultados quedan en
  `docs/eval/results/2026-12-04-fake-perf-bench-10000-usage-{base,real}.json`,
  fuera de git.
- Durante el refresco de docs el p95 de `search` pasó de 214 a 305 ms, pero
  con 14 y 24 muestras, y con menos de 40 `perf-bench diff` no decide. Una
  primera base corrida con la máquina cargada falló en ese mismo escenario
  (`the docs refresh did not end`, `perf_bench.rs:771`) y se descartó.

### Segunda revisión

Cursor estaba en su límite de uso hasta el 2026-12-23, con
`gemini-4-carbon-high` y con `gpt-5.3-codex-high`, así que `change-reviewer`
volvió a revisar en lugar de `clawg review`, sin ver el informe de la
primera ronda. Veredicto: `WARNINGS`.

| Hallazgo | Qué se hizo |
|---|---|
| W1: los tests de `Fixture` dejan carpetas en el temp de Windows | `6a03a0d9` cierra la base antes de borrar su carpeta |
| W2: una línea más larga que el presupuesto se lee entera | ya era la excepción de U6; queda anotada acá para H19 |
| W3: ningún test probaba que el día del tiempo activo fuera el local | `time_is_split_at_the_local_midnight` (`5f9f0619`), que falla si `active_by` usa offset 0 |
| W4: una unión o un borrado entre resolver el proyecto y escribir deja el id anterior | límite en `specs/usage`, por elección de la persona |
| W5: deshacer un borrado o una unión no devuelve el uso | cambio aparte, [usage-undo](../2026-12-06-usage-undo/plan.md) (154), por elección de la persona |
| W6: dos transcripts con la misma sesión se releen en cada pasada | límite en `specs/usage`; en los 781 transcripts medidos ningún id se repite entre carpetas |
| W7: una pasada sin nada nuevo no queda como la última | se mantiene, porque así dura el aviso de `doctor`; U6 lo dice (`e90f3b91`) |
| W8: `commands.md` y `data-profiles.md` contradecían el código | corregidos (`e90f3b91`) |
| S1: la pasada copiaba su texto, hasta 32 MB más | `ff7f6775` lo toma sin copiarlo si es UTF-8 válido |
| S7: el test de H15 no buscaba el usuario de Windows | busca `USER` y `USERNAME` (`4c9a6065`) |
| S2 a S6, S8, S9 | sin cambios; el test temporal de S9 no se commiteó |

### Pendiente después de publicar

- Una semana de uso con el reporte comparado con los transcripts.
