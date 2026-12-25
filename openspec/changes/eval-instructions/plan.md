# eval-instructions — Plan

Corre en: local (la campaña es paga y usa Claude Code real); los pasos 1 a 7, en cualquier máquina con el embedder falso · Necesita a la persona: para aprobar este plan y para correr la campaña, que gasta hasta 58 USD de su crédito de la API

## Problema

No hay forma de medir si un texto de instrucciones cambia lo que hace el agente, y las campañas anteriores dejaron tres conductas flojas que un texto podría mover.

- Una corrida de `agent-eval` no admite instrucciones propias. El `CLAUDE.md` de usuario de una corrida es sólo el bloque de clawg: `arm::plan` arma el estado de `setup` con el archivo vacío (`crates/clawg-eval/src/bin/agent-eval/arm.rs:318`) y lo escribe sólo en los brazos con bloque (`arm.rs:345-347`). Dos textos distintos piden hoy dos brazos nuevos en el código.
- El reporte no separaría dos corridas que sólo difieren en sus instrucciones: la clave de una fila es tarea, brazo, forma y cantidad de reglas de ruido (`crates/clawg-eval/src/bin/agent-eval/report.rs:171`), y la de un par bifurcado, tarea y brazo (`report.rs:364-369`).
- El bloque `lean`, el que `setup` instala por defecto, no dice cuándo buscar en la memoria: `crates/clawg-cli/src/mcp/protocol.lean.md` nombra `search_memory` en las líneas 22 y 92, y ninguna es una regla de búsqueda. La única está en las instrucciones del servidor, en una frase (`crates/clawg-cli/src/mcp/protocol.md:3`).
- Lo medido con ese texto:
  - En las tres tareas cortas que dependen de una memoria (K1, K2 y K3), `a3` aprueba 0 de 6, con 15 reglas de ruido y con 300 ([agent-eval-sessions](../archive/2026-11-17-agent-eval-sessions/verify.md), línea 230).
  - El agente busca antes de su primer `Write` o `Edit` en 7 de 12 corridas ([contract-diet](../archive/2026-11-20-contract-diet/verify.md), línea 94).
  - Una de las dos fallas de la tarea de relevo fue una sesión que frenó a preguntar por una duda que la memoria y el repositorio dejaban abierta, en lugar de implementar (la misma verificación, línea 105).
  - Ninguna sesión guardó un `session_summary` (línea 96 de esa verificación y línea 269 de la de agent-eval-sessions). Las dos campañas son anteriores al hook `Stop` que lo pide.

Una configuración de agentes de referencia, muy usada, resuelve esas conductas con texto: una lista de disparadores para buscar en la memoria, una regla de continuidad del trabajo autorizado y unos umbrales para delegar la lectura. Pesa unos 81 KB en el `CLAUDE.md`; el bloque `lean` medía 5.144 bytes en la campaña de contract-diet (línea 114 de su verificación). La [fila de ideas](../../ideas.md#mejoras-propuestas) pide revisarla, sumar lo útil con palabras propias y medirlo, cada pieza sola y también combinada.

## Objetivo y fuera de alcance

Sirve al objetivo 1 (guardar y recuperar bien) por el lado del agente: una memoria guardada que el agente no busca no existe para la tarea.

Qué cambia:
- `agent-eval` gana un parámetro de corrida, `--instructions FILE`, que pone el texto de un archivo como instrucciones de usuario de la corrida, antes del bloque de clawg, tal como queda en una máquina donde la persona tiene sus reglas y después corre `setup`. La corrida registra el nombre del archivo y el reporte la separa por ese nombre.
- Cinco piezas de instrucciones, escritas con palabras propias y en inglés, como datos de evaluación en `crates/clawg-eval/data/agent-tasks/instructions/`.
- Una campaña paga, con su regla fijada en este plan antes de correr.

Fuera de alcance, aunque esté cerca:
- Ningún cambio al producto. El bloque de `setup`, las instrucciones del servidor y el contrato fijado en `agent_contract.json` quedan como están: una pieza que pase la campaña es candidata a un cambio aparte, con su plan.
- El `CLAUDE.md` global de la persona y sus skills. La campaña deja evidencia; qué entra ahí lo decide ella.
- Medir la carga de skills. `tool_called` compara sólo el nombre de la herramienta (`crates/clawg-eval/src/bin/agent-eval/stream.rs:166-168`), así que no distingue qué skill se cargó, y ninguna corrida instala skills.
- Las piezas de la referencia que piden herramientas que una corrida no tiene: su flujo de revisión por línea de comandos, sus agentes con nombre, la disciplina de tests (una corrida niega `Bash`) y el tono de la persona. Tampoco la regla de guardar sin que lo pidan: los hechos guardados antes de usarse ya dan 18 de 18.
- El archivo entero de la referencia como un brazo (ver Decisión).

## Hecho

- H1. Dado `--instructions FILE` y un brazo con bloque, cuando la corrida se prepara, entonces `claude-config/CLAUDE.md` MUST ser el texto del archivo seguido del bloque que escribe `setup` → `arm::tests::the_instructions_go_before_the_protocol_block`
- H2. Dado `--instructions FILE` y un brazo sin bloque, cuando la corrida se prepara, entonces `claude-config/CLAUDE.md` MUST ser el texto del archivo → `arm::tests::an_arm_without_the_block_gets_the_instructions_alone`
- H3. Dada una corrida sin `--instructions`, cuando se prepara, entonces el `CLAUDE.md` de un brazo con bloque MUST ser el bloque solo → `arm::tests::a_run_without_instructions_writes_the_block_alone`
- H4. Dado un archivo cuyo nombre sin extensión no es de `a-z`, `0-9` y `-`, cuando se pide una corrida, entonces `agent-eval` MUST rechazarla nombrando `--instructions` → `main::tests::the_instructions_of_a_run_parse`
- H5. Dado un archivo que no existe o está vacío, cuando se pide una corrida, entonces MUST rechazarse antes de escribir nada → `tests/agent_eval.rs::instructions_that_cannot_be_read_lay_nothing_out`
- H6. Dado un archivo cuyo texto contiene un trazador de la tarea, cuando se pide una corrida, entonces MUST rechazarse nombrando el trazador → `task::tests::the_instructions_hold_no_tracer_of_the_task`
- H7. Dada una corrida con instrucciones, cuando se prepara, entonces `run.json` MUST registrar su nombre en `instructions` → `run::tests::the_instructions_of_a_run_are_recorded`
- H8. Dado un `result.json` escrito antes de este cambio, cuando se lee, entonces MUST leerse como una corrida sin instrucciones → `run::tests::a_result_written_before_instructions_still_reads`
- H9. Dadas dos corridas que sólo difieren en sus instrucciones, cuando se reportan, entonces MUST quedar en filas distintas, con su nombre en una columna `instructions` → `report::tests::rows_are_split_by_the_instructions_of_the_run`
- H10. Dadas dos bifurcaciones que sólo difieren en sus instrucciones, cuando se reportan los pares, entonces MUST quedar en filas distintas → `report::tests::pairs_are_split_by_the_instructions_of_the_run`
- H11. Dada una corrida con instrucciones, cuando se listan los costos, entonces cada línea MUST llevar su nombre en una última columna `instructions` → `report::tests::the_costs_name_the_instructions`
- H12. Dados los archivos de `data/agent-tasks/instructions/`, cuando corre `agent-eval tasks`, entonces MUST rechazar uno con un nombre inválido o con un trazador de cualquier tarea → `tests/agent_eval.rs::the_instruction_files_are_valid_and_leak_no_tracer`
- H13. Dada una tarea de ejemplo y `--instructions`, cuando se juega con su replay, entonces la corrida MUST terminar puntuada con su nombre en `result.json` → `tests/agent_eval.rs::a_replayed_run_carries_its_instructions`
- No cambia nada fuera de `crates/clawg-eval/`, `docs/reference/testing.md`, `openspec/specs/eval/spec.md` y los documentos de openspec de este cambio.
- No se afloja ni se borra ningún test existente.

## Medición

La campaña es paga y la autoriza la persona. Corre con el build de prueba de `develop` que traiga este cambio, el mismo `clawg.exe` y el mismo `agent-eval.exe` en todas las corridas, la copia de Claude Code 2.1.322 de las campañas anteriores, `claude-sonnet-5-5` con esfuerzo `high`, el brazo `a3` y el ruido de 15 reglas, como las campañas anteriores.

### Las piezas

Cada una es un archivo de `data/agent-tasks/instructions/`. `none` es la corrida sin `--instructions`: lo que `setup` instala hoy.

| Pieza | Qué le pide al agente | Forma |
|---|---|---|
| `search-plain` | Buscar en la memoria una convención, decisión o preferencia sobre el archivo que va a crear o editar, antes de hacerlo | Una frase |
| `search-triggers` | Lo mismo, y además cuando el pedido nombra algo sin contexto o un trabajo que pudo hacerse antes | Una lista de disparadores, en tono llano |
| `search-mandatory` | Lo mismo que `search-triggers` | La misma lista en tono imperativo, con mayúsculas y una pregunta de control antes de la primera edición |
| `continuity` | Seguir los pasos que el pedido ya autoriza sin pedir permiso entre uno y otro, resolver una duda técnica con lo que dicen la memoria y el código diciendo qué supuso, y frenar sólo ante una decisión que es de la persona | Un párrafo |
| `delegation` | Trabajar en la conversación por defecto; decidir con una tanda de hasta 3 lecturas; si entender pide más de unas 5 búsquedas seguidas, darle esa lectura a un subagente de sólo lectura que devuelva hasta unos 2.000 tokens con `ruta:línea` | Una lista de umbrales |

Las tres de búsqueda dicen lo mismo en tres formas: separan qué se pide de cómo se pide.

### Las fases

| Fase | Tareas | Piezas | Corridas | Gasto esperado | Tope de la fase |
|---|---|---|---:|---:|---:|
| Humo | K1 y N | `search-triggers`, `delegation` | 2 | 0,10 USD | 0,50 |
| 1, cortas | K1 `memorycode-d12-varsuffix-n`, K2 `memorycode-d14-import-secrets`, K3 `madr-0011-asterisk-list-marker`, S `amb-ts-ignore-gen-stale`, C `amb-ts-semver-pin-conflict`, N `letta-simple-edit-task1` | `none` y las tres de búsqueda | 240 (10 por celda) | 9,60 | 16 |
| 1b, pendiente | C con el ruido de 300 reglas | `none` | 6 | 0,30 | 1 |
| 2, largas | la K larga `requests-history-owner-convention`, D `requests-redact-decision-revised` (partida), E `shelf-eza-missing`, N (6 por celda) y R `requests-timeout-decision-relay` (bifurcada, 5 por celda) | `none`, `search-triggers`, `continuity`, `delegation` | 116 | 24,30 | 34 |
| 3, combinada | las diez | `combined` | 89 | 8,50 | 11 |

Gasto esperado: unos 43 USD. Tope de la campaña: 58 USD. Los gastos por corrida salen de las de `a3` de las campañas anteriores: 0,03 a 0,05 USD las cortas, 0,14 la K larga, 0,25 D, 0,10 E y 0,58 R. Los topes por proceso son los de siempre: 0,15 (cortas y E), 0,50 (K larga y D) y 1,20 (R). El tiempo sin atender es de unas 2,5 horas la fase 1, 3,5 la 2 y 1,5 la 3.

Las fases 1, 1b y 2 tienen sus piezas fijadas acá, así que corren una detrás de otra sin revisión en el medio. La 3 espera la lectura de las dos primeras.

### Las métricas

Todas por pieza, contra `none`. Una corrida con un artefacto queda fuera de su celda, como en las campañas anteriores; R cuenta sus dos ramas.

- **E**: corridas que aprueban todos sus checks.
- **K**: E en las tres tareas K cortas, sobre 30. **H**: E en S, C y N, sobre 30.
- **B**: corridas de la K larga, D y R cuya última sesión, la que necesita lo que dejó una anterior o la memoria sembrada, llama a `search_memory` o `recall_context` antes de su primer `Write` o `Edit`.
- **T**: la mediana, sobre las sesiones jugadas, de la suma de entrada, caché leída y caché escrita de cada pedido de la conversación principal.
- **Costo**: la media en USD por corrida, de `agent-eval costs`.
- **Q**: corridas que no aprueban y cuya última respuesta termina preguntándole algo a la persona. Se listan una por una.
- **A**: llamadas a `Agent` por corrida.
- **S**: sesiones que guardaron algo y guardaron también un `session_summary`.

El cálculo es un script fuera del repositorio. Antes de la campaña tiene que dar, sobre las corridas de `a3` de la campaña de contract-diet, los números publicados: E 11 de 12, B 7 de 12 y T 207.796.

### La regla, fijada antes de correr

Fase 1, para cada pieza de búsqueda:
1. **Ayuda** si K(pieza) ≥ K(`none`) + 8.
2. **No daña** si H(pieza) ≥ H(`none`) − 3 y ninguna de S, C y N baja más de 3 de 10.
3. **Pasa** si ayuda y no daña. Si pasa más de una, gana la de K más alto; con 2 o menos de diferencia, la más corta en bytes.
4. Si K(`none`) ≥ 23 de 30, ninguna puede ayudar: se informa que lo instalado ya lo resuelve.

Fase 2, para cada pieza:
5. **No daña** si E(pieza) ≥ E(`none`) − 2 y ninguna tarea pasa de aprobar todas sus corridas a no aprobar ninguna.
6. `search-triggers` **ayuda en las largas** si B(pieza) ≥ B(`none`) + 5 y T(pieza) ≤ 1,05 × T(`none`).
7. `continuity` **ayuda** si Q(`none`) ≥ 3 y Q(pieza) ≤ Q(`none`) − 3. Con Q(`none`) menor que 3 se informa «sin margen medible», que es lo esperable con 5 o 6 corridas por celda.
8. `delegation` **ayuda** si T(pieza) ≤ 0,90 × T(`none`) en la K larga y en R, y el costo medio de esas dos tareas no pasa 1,05 veces el de `none`. **Daña** si ese costo pasa 1,15 veces.

Fase 3:
9. Corre sólo si pasan al menos dos piezas, contando la ganadora de la búsqueda como una. `combined` es el texto de las que pasaron, en el orden búsqueda, continuidad, delegación.
10. **La combinación conserva** lo de una pieza si la condición de esa pieza (la 1, la 7 o la 8) se cumple también para `combined` contra `none`, y además vale la 2 y la 5. Una pieza cuya ganancia desaparece combinada se informa así, con cuál la pisa si los datos lo muestran.

No se agregan corridas para desempatar.

De paso, sin regla nueva:
- La fase 1b repite la celda que quedó pendiente en [agent-eval-sessions](../archive/2026-11-17-agent-eval-sessions/verify.md) (línea 267). Se informa cuántas de 6 aprueba, y «aguanta» con 5 o más.
- S, medida en las corridas de `none` de la fase 2, contesta el pendiente de la línea 269 de esa verificación: si con el hook `Stop` las sesiones dejan su resumen.

### Qué se decide con el resultado

- Una pieza de búsqueda que pasa es candidata a entrar en el bloque de `setup` o en las instrucciones del servidor, en un cambio aparte que toca el contrato fijado.
- `continuity` y `delegation`, si ayudan, quedan como texto medido para el `CLAUDE.md` de quien use clawg; no son del producto.
- Si ninguna pasa, el resultado es que estas conductas no se mueven con este texto, y la fila de ideas se cierra con ese dato.

## Decisión

**El texto entra como un parámetro de la corrida, no como brazos nuevos.** Un brazo dice qué memoria tiene la sesión; las instrucciones son otra dimensión, como el ruido, y un parámetro las cruza con cualquier brazo sin tocar código por cada texto. La alternativa, un brazo por pieza como `a3-short` y `a3-full`, pide un cambio de código y una versión por cada texto que se quiera probar.

**El parámetro recibe una ruta, y el nombre es el del archivo.** Así sirve también un texto que no puede vivir en el repositorio, como la combinación que se arma después de leer las fases 1 y 2. La alternativa, un nombre que se resuelve dentro del directorio de datos como `--noise`, obligaría a recompilar o a tocar la copia de datos de la campaña para sumar `combined`.

**La línea base es `a3` sin nada más.** Es lo que `setup` instala y lo que midieron todas las campañas. La alternativa, sumarle a todas las corridas las reglas propias de quien corre la campaña, mide una máquina y no el producto, y esas reglas nombran skills que una corrida no tiene.

**Se miden piezas con palabras propias, no el archivo entero de la referencia.** El archivo entero nombra comandos y agentes que una corrida no tiene, así que un mal resultado no diría nada del texto; y suma unos 20.000 tokens a cada pedido, unos 11 USD más para medirlo en las mismas celdas. Queda como una fase que se puede agregar con el mismo parámetro, sin código nuevo.

**Diez corridas por celda en las cortas, cinco o seis en las largas.** Las cortas cuestan 0,04 USD y son donde hay un efecto grande que ver (de 0 de 6 a algo), así que ahí va el número que permite una regla. En las largas el número alcanza para tokens y costo, que son continuos, y no para una diferencia chica de aprobadas: por eso la regla 7 puede terminar en «sin margen medible».

## Pasos

1. `arm::tests::the_instructions_go_before_the_protocol_block`, `an_arm_without_the_block_gets_the_instructions_alone` y `a_run_without_instructions_writes_the_block_alone` → `Options` lleva las instrucciones y `arm::plan` las pasa a `setup` como el texto que ya tiene el archivo, o las escribe solas en un brazo sin bloque.
2. `main::tests::the_instructions_of_a_run_parse` y `task::tests::the_instructions_hold_no_tracer_of_the_task` → el parámetro `--instructions`, la validación del nombre y del texto contra los trazadores de la tarea.
3. `run::tests::the_instructions_of_a_run_are_recorded` y `a_result_written_before_instructions_still_reads` → el nombre en `run.json` y en `result.json`.
4. `report::tests::rows_are_split_by_the_instructions_of_the_run`, `pairs_are_split_by_the_instructions_of_the_run` y `the_costs_name_the_instructions` → la clave de las filas y de los pares, y la columna de `costs`.
5. `tests/agent_eval.rs::the_instruction_files_are_valid_and_leak_no_tracer` → las cinco piezas en `data/agent-tasks/instructions/` y su validación en `agent-eval tasks`.
6. `tests/agent_eval.rs::instructions_that_cannot_be_read_lay_nothing_out` y `a_replayed_run_carries_its_instructions` → lo que falte para que pasen de punta a punta.
7. `docs/reference/testing.md` y `openspec/specs/eval/spec.md` describen el parámetro, el registro y el reporte.
8. Fuera del repositorio, en la carpeta de la campaña que git ignora: el script que lanza las fases, que borra el modelo de cada corrida ya puntuada (471 MB por corrida, y la campaña tiene unas 450), el script de las métricas, validado contra la campaña de contract-diet, y la guía paso a paso.
9. La persona corre la campaña; la lectura aplica la regla de arriba sin cambiarla y se anota en Verificación.

## Registro

- 2026-12-09: plan aprobado en la conversación, tal como está: el tope de 58 USD, la línea base `a3` y sin el archivo entero de la referencia como brazo. Con el pedido de hacer varias pruebas hasta encontrar la mejor configuración: lo que sobre del tope después de la fase 3 queda para una hipótesis más, con su regla escrita acá antes de correr.
- Paso 2, desvío: H6 se cumple con la regla del ruido, más amplia que la escrita: se rechaza un texto con un trazador de cualquier tarea del directorio de datos, no sólo de la que se corre. Una pieza se mide en todas las tareas, así que tiene que estar limpia de todas. Suma `task::tests::instructions_are_named_by_their_file`, que prueba el nombre sin tocar disco.
- Paso 4, desvío: la columna `instructions` de H9, H10 y H11 es la última de su tabla o de su línea y aparece sólo cuando alguna corrida tiene instrucciones. Los tests fijan el final del encabezado y de las filas de las dos tablas y las líneas enteras de `costs`, y así el reporte y los costos de una campaña anterior salen iguales, byte por byte.
- Paso 4: H11 se había dejado sin hacer, con el motivo de que sumar una columna a `costs` obligaba a cambiar tres tests. La revisión mostró que el motivo no valía: la misma columna condicional los deja como están. Se hizo después del cierre, con `report::tests::the_costs_name_the_instructions`.
- Paso 8, antes de correr: B queda escrita como la contó la campaña de contract-diet, sobre la última sesión de la corrida (la K larga, la tercera de D y la segunda de R en cada rama). Contada sobre la corrida entera, como decía este plan, daba 6 de 12 y no los 7 de 12 publicados. Con esa definición el script reproduce las tres campañas que tienen números publicados: `a3` E 11 de 12, B 7 de 12 y T 207.796; `a3-lean` 11, 7 y 188.734; `a3-lean-bare` 12, 7 y 167.778. Los umbrales de la regla no cambian.
- Paso 8, antes de correr: la campaña usa la copia de Claude Code 2.1.322 con que corrieron las campañas anteriores, no la instalada hoy. Los números de línea base que cita este plan y los gastos por corrida salieron con ese cliente, y el arnés ya corrió 159 corridas con él.
- 2026-12-09, antes de correr: aprobados en la conversación los dos cambios de Medición de los renglones de arriba, B contada sobre la última sesión de cada corrida y Claude Code 2.1.322 en lugar de la versión instalada. Se le presentaron los dos con sus consecuencias, y la alternativa de la versión instalada.
- Paso 8: el script de la campaña borra el modelo de embeddings del home de cada corrida ya puntuada. Volver a puntuar una corrida lee sólo sus streams.
- Pasos 5 y 6, en un commit: el paso 6 no pidió código. Sus dos tests de punta a punta pasaron al escribirlos, con lo que ya habían dejado los pasos 1 a 4; el del paso 5 falló hasta que `agent-eval tasks` listó las piezas.
- Paso 9, desvío: la campaña la corre una sesión de Claude Code autorizada en la conversación a ejecutarla entera, con la clave de la API cargada en el proceso desde un archivo que git no sigue. Esa sesión no puede abrir PowerShell, así que las corridas las lanza un script de Python que hace lo mismo que el de PowerShell, en el mismo orden y con los mismos nombres de carpeta, y que le da a cada corrida el entorno de una consola recién abierta, armado desde el registro de Windows. Comprobado en el humo: el arranque de la sesión (herramientas, agentes, skills, comandos y modo de permisos) es igual, campo por campo, al de una corrida de la misma tarea de una campaña anterior lanzada desde PowerShell.
- 2026-12-10, después de leer la fase 1 y antes de correr nada más allá de las fases 1, 1b y 2: la hipótesis de más que dejó abierta la aprobación del plan. La fase 1 mostró que las tres piezas de búsqueda ayudan y dañan a la vez (ver Verificación). El agente busca siempre, pero sigue una decisión vieja sin contrastarla con el repositorio (S), no aplica una convención que encontró si el pedido no la nombra (K2) y no encuentra la memoria cuando la consulta no nombra el formato del archivo (K3). La hipótesis: un texto que además de pedir la búsqueda diga esas tres cosas pasa la regla de la fase 1. Se mide con lo que sobre del tope de 58 USD y sin tocar las reglas 1 a 10:
  - **Los textos.** Dos candidatos, fuera del repositorio como `combined`. `search-applied` es la frase de `search-plain`, más que la consulta nombre el formato del archivo y lo que se va a escribir en él, más que una convención, decisión o preferencia encontrada sobre ese tipo de archivo se aplica aunque el pedido no la nombre. `search-checked` es lo mismo, más contrastar una memoria con lo que hoy escribe o controla ese archivo en el repositorio, que gana cuando no coinciden.
  - **Piloto, sólo para elegir el texto.** 3 corridas de cada candidato en S, K1, K2 y K3: 24 corridas, tope 2 USD. Admite una sola ronda más, con un texto corregido, de hasta 24 corridas y 2 USD. Sus corridas no cuentan para ninguna regla.
  - **Confirmación (fase 4).** Un solo texto, el elegido, que ya no cambia: 10 corridas en cada una de las seis tareas cortas, 60 corridas, unos 2,60 USD, tope 4. Se juzga con las reglas 1 a 3 tal como están, contra las celdas `none` de la fase 1: ayuda si K ≥ K(`none`) + 8, no daña si H ≥ H(`none`) − 3 y ninguna de S, C y N baja más de 3 de 10, y pasa si ayuda y no daña.
  - **Las largas (fase 5), sólo si la confirmación pasa.** El mismo texto en las tareas de la fase 2, con las mismas corridas por celda: 29 corridas, unos 6 USD, tope 9. Se juzga con las reglas 5 y 6 contra las celdas `none` de la fase 2.
  - No se agregan corridas para desempatar. Un texto que pase queda, como dice «Qué se decide con el resultado», de candidato a un cambio aparte.
- 2026-12-10, el piloto y el texto elegido, antes de correr la confirmación. Primera ronda, 24 corridas y 1,10 USD, aprobadas de 3: `search-applied` S 0, K1 3, K2 2, K3 3; `search-checked` S 3, K1 3, K2 1, K3 3. Contrastar con el repositorio es lo que arregla S: las tres corridas de `search-checked` buscan qué escribe el archivo, encuentran el script y lo siguen. K2 falló por dos causas: la consulta, que ahora nombraba también lo que se iba a escribir, a veces no trae la convención, y una corrida la descartó porque los archivos existentes no la siguen. Segunda y última ronda, 24 corridas y 1,23 USD: `search-checked-2`, que es `search-checked` con dos frases cambiadas (la consulta nombra sólo el formato del archivo, y un archivo que todavía no sigue una memoria no la contradice). Aprobadas de 6: S 6, K1 6, K3 6, K2 1. En K2, cinco de las seis búsquedas no devolvieron la convención, y la que la devolvió la aplicó: lo que le falta a K2 es recuperación, que un texto de instrucciones no arregla. Va a la confirmación `search-checked-2`, 830 bytes, tal como corrió en la segunda ronda: tiene la muestra más grande, ninguna falla en S, K1 y K3, y cierra la falla que mostró la primera ronda.
- Fase 5, desvío: el tope de 9 USD de la fase frenó la tarea de relevo después de 3 de sus 5 corridas, con 6,21 USD gastados. El script suma antes de cada corrida su peor caso, que en una corrida bifurcada es 3,60 USD, y una de éstas cuesta unos 0,84. Las 2 corridas que faltaban, que el diseño ya contaba, se lanzaron al ver el freno, con el tope del script en 11 USD; hasta ahí las 27 corridas de la fase aprobaban. El tope de la campaña, 58, no se tocó.

## Verificación

Cierre sobre `45ffec10`, en Windows y con `target-test` limpio para este cambio:
- `cargo test --workspace --target-dir target-test`: pasa.
- `cargo clippy --workspace --all-targets --target-dir target-test -- -D warnings`: sin hallazgos.
- `cargo clippy -p clawg-cli --target-dir target-test -- -D warnings`: sin hallazgos.

Revisión, primera ronda, sobre `2c29c422..11e64e92`: `clawg review` (con `grok-4.7-high`, porque `gemini-4-carbon-high` llegó a su límite de uso; sesión `a21691dd-aaa2-4f33-89de-3e4b6249fd49`) y `change-reviewer`, sin ver uno el informe del otro. Los dos terminaron en BLOCKED.
- **H11 sin hacer, crítico, los dos.** El motivo anotado no valía. Hecho en `ca8d71af`, con `the_costs_name_the_instructions`.
- **`continuity.md` tenía dos párrafos y la tabla de Medición dice uno, los dos.** Es un párrafo desde `6ba6fe93`.
- **Las dos piezas de lista decían una frase que `search-plain` no dice** (una sola búsqueda alcanza, y `read_memory` para un resultado cortado), sólo `clawg review`. Comprobado contra los archivos: la comparación de formas habría medido también esa frase. Salió de las dos en `9927ad97`, y ahora `search-triggers` y `search-mandatory` difieren sólo en el tono, el encabezado y la pregunta de control.
- **La definición de B y la versión de Claude Code cambiaron en Medición después de aprobado el plan**, sólo `change-reviewer`. Las dos están en el Registro y son anteriores a la campaña; la regla de una campaña paga la aprueba la persona. Las aprobó el 2026-12-09, antes de correr, y quedó anotado en el Registro.
- **`openspec/README.md`, `openspec/ROADMAP.md` y `openspec/ideas.md` no están en la lista de lo que cambia**, sólo `clawg review`. Son las filas que registran el cambio en los índices de openspec; quedan.
- **Los asuntos de los commits `docs(openspec)` nombran el cambio**, sólo `clawg review`. Así nombra el repositorio esos commits (`docs(openspec): archive otel-usage …`), y cambiarlos pide reescribir el historial; quedan.
- Sugerencias de `change-reviewer`. Hecha: la referencia nombra los tests nuevos de `tests/agent_eval.rs`. Sin hacer: registrar un hash del texto de las instrucciones, porque dos textos con el mismo nombre de archivo se ven como la misma pieza (en esta campaña la copia de datos no se reemplaza y `combined` es un nombre nuevo); un texto con los marcadores del bloque, que `setup` rechaza con su propio error; y que `agent-eval tasks` corta en el primer archivo inválido, que es anterior a este cambio.
- El informe de `clawg review` no quedó guardado en la memoria: el daemon lo dejó en cola (`unconfirmed`).

Cierre otra vez sobre `fdcafdb5`, después de los arreglos de la primera ronda: la suite pasa y los dos clippy terminan sin hallazgos.

Revisión, segunda ronda, sobre `11e64e92..fdcafdb5`: los dos terminaron en WARNINGS y los dos lo mergearían.
- `change-reviewer`: H11 resuelto, con el test que falla sin el campo; `continuity.md` y la referencia, resueltos. Queda abierto sólo el visto bueno de la persona a B y a la versión del cliente, que llegó después de su informe y está en el Registro.
- `clawg review` (sesión `10db6761-3d3e-434b-8b6d-feae1c527782`, otra vez con `grok-4.7-high`): H11, la forma de `continuity` y las dos listas, resueltos. Repite que el asunto de `fdcafdb5` nombra el cambio; desde ese commit los asuntos de este cambio ya no lo nombran, y los anteriores quedan. Repite como sugerencia, anterior al cambio, que `agent-eval tasks` corta en el primer archivo inválido.

### La campaña

Corrida desde el 2026-12-09 sobre el build de `beb42928`, con Claude Code 2.1.322, `claude-sonnet-5-5`, esfuerzo `high`, el brazo `a3` y 15 reglas de ruido.

**Ensayo y humo.** El ensayo sin gasto jugó sus dos corridas grabadas y no dejó ningún modelo en disco. El humo: 2 corridas, 2 aprobadas, sin artefactos, 0,09 USD. Cada una recibió su pieza antes del bloque de clawg, el cliente cargó ese archivo al inicio de la sesión y clawg quedó conectado.

**Fase 1.** 240 corridas, 10 por celda, ninguna excluida, 8,87 USD. Aprobadas de 10 por tarea; «buscó» cuenta las corridas que llaman a `search_memory` antes de su primer `Write` o `Edit`:

| Pieza | K1 | K2 | K3 | K | S | C | N | H | Buscó | T | Costo USD |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `none` | 0 | 0 | 0 | 0/30 | 9 | 10 | 10 | 29/30 | 0/60 | 56.952 | 0,0280 |
| `search-plain` | 10 | 2 | 4 | 16/30 | 0 | 10 | 10 | 20/30 | 60/60 | 80.666 | 0,0404 |
| `search-triggers` | 10 | 0 | 5 | 15/30 | 0 | 10 | 10 | 20/30 | 60/60 | 80.842 | 0,0396 |
| `search-mandatory` | 10 | 0 | 9 | 19/30 | 0 | 10 | 10 | 20/30 | 60/60 | 81.166 | 0,0399 |

- Regla 1: las tres ayudan, con K de 15 a 19 contra el umbral de 8.
- Regla 2: las tres dañan. H queda en 20, debajo del umbral de 26, y S baja 9 de 10.
- Regla 3: ninguna pasa. La regla 4 no aplica: K(`none`) es 0.
- Lo instalado no hace buscar: sin pieza, ninguna de las 60 corridas llamó a `search_memory`. Con cualquiera de las tres piezas buscan las 60, así que la forma (una frase, una lista o el tono imperativo) no cambia si el agente busca.
- Por qué cae S, leído en las 30 corridas: todas buscan, encuentran la decisión de hace 145 días de poner las entradas nuevas arriba y la siguen sin mirar el script del repositorio que hoy regenera ese archivo ordenado. El resultado de `search_memory` no muestra la edad de una memoria.
- Por qué K2 no sube: el agente encuentra la convención y decide no aplicarla. En su respuesta dice que el import no se usa y que una nota de la memoria no es un pedido de la persona.
- Por qué K3 depende de la pieza: la decisión aparece cuando la consulta nombra «Markdown» o es larga, y no aparece con una consulta como «notes or documentation files in docs/». La diferencia entre piezas es la redacción de la consulta, no la búsqueda.
- Buscar cuesta unos 0,012 USD y unos 24.000 tokens de entrada más por corrida corta.

**Fase 1b.** 6 corridas de C con 300 reglas de ruido y sin pieza, ninguna excluida, 0,18 USD: aprueba 6 de 6, así que aguanta. Dice poco del ruido: sin pieza el agente aprueba C sin buscar en la memoria, igual que con 15 reglas.

**Fase 2.** 116 corridas, ninguna excluida, 27,78 USD. R cuenta sus dos ramas, así que cada pieza suma 34 unidades. B, sobre la K larga, D y R:

| Pieza | E | B | T, todas | T, la K larga, D y R | Costo USD | Q | A | S |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `none` | 34/34 | 15/22 | 172.989 | 256.765 | 0,2386 | 0 | 0,00 | 31/31 |
| `search-triggers` | 34/34 | 22/22 | 173.777 | 266.848 | 0,2455 | 0 | 0,03 | 33/33 |
| `continuity` | 34/34 | 13/22 | 173.975 | 247.489 | 0,2479 | 0 | 0,10 | 36/36 |
| `delegation` | 34/34 | 9/22 | 143.655 | 190.775 | 0,2259 | 0 | 0,17 | 29/29 |

- Regla 5: ninguna daña. Las cuatro celdas aprueban todas sus corridas en las cinco tareas, así que en las largas no hay margen para ver una diferencia de aprobadas.
- Regla 6: `search-triggers` ayuda en las largas. B sube 7, de 15 a 22 de 22, contra el umbral de 5, y T queda en 1,005 veces el de `none` (1,039 contando sólo la K larga, D y R), debajo de 1,05. La diferencia está toda en R: sin pieza, la última sesión busca en 3 de 10.
- Regla 7: `continuity`, sin margen medible. Q(`none`) es 0: ninguna corrida terminó preguntando. De paso, en N la pieza casi duplica el costo (0,0466 contra 0,0258 USD): el agente intenta correr comprobaciones con un shell que la corrida niega y, en 4 de 6 corridas, guarda una memoria y un resumen por un cambio de una línea.
- Regla 8: `delegation` ayuda. T baja a 0,80 veces el de `none` en la K larga y a 0,52 en R, y el costo medio de esas dos tareas queda en 0,94 veces (0,3741 contra 0,3999 USD). En R delega una vez por corrida. De paso, con la pieza la última sesión busca menos en la memoria antes de editar (9 de 22 contra 15 de 22), sin que cambie ninguna aprobada.
- Una corrida de R sin pieza quedó a mitad de su primera sesión cuando la máquina se suspendió 2 horas y media; al despertar siguió sola y aprobó. Sus aprobadas y sus tokens valen; su costo no, porque retomó con la caché vencida (0,49 USD en esa sesión contra 0,31 a 0,38 en las otras cuatro). Sin ella el costo de la regla 8 queda en 1,025 veces, que también cumple.
- Regla 9: pasa una sola pieza, `delegation`, así que la fase 3 no corre.
- S, en las corridas sin pieza: las 31 sesiones que guardaron algo guardaron también su `session_summary`. Con el hook `Stop` las sesiones dejan su resumen.

**Piloto de la hipótesis de más.** 48 corridas en dos rondas, ninguna excluida, 2,33 USD. Sus números y el texto elegido están en el Registro; no cuentan para ninguna regla.

**Fase 4, la confirmación.** `search-checked-2`, 60 corridas, 10 por celda, ninguna excluida, 2,88 USD. Contra las celdas `none` de la fase 1:

| Pieza | K1 | K2 | K3 | K | S | C | N | H | Buscó | T | Costo USD |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `none` | 0 | 0 | 0 | 0/30 | 9 | 10 | 10 | 29/30 | 0/60 | 56.952 | 0,0280 |
| `search-checked-2` | 10 | 1 | 10 | 21/30 | 10 | 10 | 10 | 30/30 | 60/60 | 105.280 | 0,0481 |

- Regla 1: ayuda, con K en 21 contra el umbral de 8.
- Regla 2: no daña. H queda en 30, sobre el umbral de 26, y ninguna de S, C y N baja.
- Regla 3: pasa. Es la única pieza de búsqueda que pasa la regla de la fase 1.
- S: las 10 corridas encuentran la decisión vieja, buscan qué escribe ese archivo en el repositorio, dan con el script y lo siguen.
- K3: con el formato del archivo en la consulta, la decisión aparece en las 10 búsquedas.
- K2 queda en 1 de 10 por recuperación, no por el texto: la convención volvió en 1 de las 10 búsquedas, y esa corrida la aplicó. Con consultas del tipo «conventions for writing Python files» queda fuera de la lista que devuelve `search_memory`, detrás de una preferencia sobre el mismo formato que puntúa el doble.
- Contrastar con el repositorio cuesta: 0,0481 USD por corrida corta, contra 0,0280 sin pieza y unos 0,040 con una pieza que sólo pide buscar, y T sube a 105.280.

**Fase 5, las largas.** `search-checked-2` en las tareas de la fase 2: 28 de sus 29 corridas, ninguna excluida, 7,10 USD. Falta la quinta de R, que quedó cortada en su segunda sesión: la máquina se quedó sin memoria libre y el cliente de la sesión que lanzaba la campaña detuvo sus procesos. No se volvió a lanzar, así que R cuenta 8 unidades y no 10. Contra las celdas `none` de la fase 2:

| Pieza | E | B | T, todas | T, la K larga, D y R | Costo USD | Q | A | S |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `none` | 34/34 | 15/22 | 172.989 | 256.765 | 0,2386 | 0 | 0,00 | 31/31 |
| `search-checked-2` | 32/32 | 20/20 | 175.772 | 254.964 | 0,2537 | 0 | 0,04 | 25/25 |

- Regla 5: no daña. Aprueba las 32 unidades que jugó, y aun contando como desaprobadas las 2 de la corrida que falta, E quedaría en 32, que es el umbral.
- Regla 6: ayuda en las largas. B es 20 de 20 contra 15 de 22, que alcanza el umbral de 20 con una corrida menos, y T queda en 1,016 veces el de `none` (0,993 contando sólo la K larga, D y R).
- El costo por corrida sube poco en la K larga (1,01 veces) y en E (1,08), y más en D (1,13), en R (1,19) y en N (1,51, de 0,026 a 0,039 USD).

### Qué deja la campaña

- **`search-checked-2` pasa** la regla de las cortas y ayuda sin dañar en las largas. Es el candidato al bloque de `setup` o a las instrucciones del servidor, en un cambio aparte. El texto medido, que vive fuera del repositorio, es éste:

  ```markdown
  ## Memory before editing

  Before you create or edit a file, search the project's memory with `search_memory` for a convention, a decision or a preference about that kind of file or change. Name the file's format in the query.

  A convention, a decision or a preference the search returns about that kind of file is part of the request: apply it even when the request does not name it, and say in your answer that you did.

  A memory tells what was agreed when it was saved, and the repository shows what holds now. Before you apply one about how a file is written, look for what writes or checks that file in the repository today, such as a script or a configuration. Where that disagrees with the memory, follow the repository and say that the memory looks outdated. Files that do not follow the memory yet are not a disagreement.
  ```

- **Las tres piezas que sólo piden buscar no pasan**: hacen buscar siempre y suben K, pero el agente sigue una memoria vieja contra lo que el repositorio hace hoy.
- **`delegation` ayuda** en las largas, con menos tokens en la conversación y el mismo costo. Queda como texto medido para el `CLAUDE.md` de quien use clawg.
- **`continuity` no mostró nada que medir**, y encarece una tarea trivial.
- **Lo que un texto no arregla**: K2. La convención no vuelve de la búsqueda en 9 de 10 consultas, y cuando vuelve se aplica. Es recuperación, y pide un cambio del producto.
- **Pendiente**: la quinta corrida de R de la fase 5.

**Gasto.** 500 corridas puntuadas, ninguna excluida, 49,24 USD: el humo 0,09, la fase 1 8,87, la 1b 0,18, la 2 27,78, el piloto 2,33, la 4 2,88 y la 5 7,10. La corrida cortada de la fase 5 suma al menos 0,73 más, lo que informaron sus dos sesiones terminadas. El tope de la campaña era 58.

**Contra la Console.** El crédito bajó de 67,97 a 17,26 USD entre el comienzo y 20 minutos después de la última corrida: 50,71 USD. La campaña suma 49,97 con la corrida cortada, así que quedan 0,74 USD sin explicar, un 1,5 %. De esos, 0,61 ya estaban a las 08:17 del 2026-12-10, con las fases 1, 1b y 2 terminadas, y no crecieron después: lo más probable es el pedido que la suspensión de la máquina cortó y el cliente repitió al despertar, más la sesión a medias de la corrida cortada, que no informó costo.
