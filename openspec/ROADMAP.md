# Roadmap

Qué sigue y en qué orden. Es el único lugar que ordena lo pendiente: [README.md](README.md) es el mapa de lo que existe y cada cambio guarda su detalle en su carpeta. Lo terminado sale de acá.

**Las dos etapas anteriores están cumplidas:**

- **clawg es la única memoria de Claude Code** desde el corte de Engram del 2026-11-20 (abajo), y Cursor tuvo 0 sesiones en el piloto.
- **clawg funciona bien todos los días, en todos los proyectos, sin funciones nuevas**, cerrada el 2026-12-06. La meta pedía dos semanas seguidas de uso normal con tres criterios: el resumen de la sesión anterior entero en al menos 95 de cada 100 contextos de arranque (`context.cut`), `clawg doctor` sin errores con `ingest.failed` en 0, y más de la mitad de las sesiones que guardan algo con su `session_summary`. La primera semana (2026-11-22 a 2026-11-29, con 0.96.0) no la cumplió: el resumen llegó entero en 45 de 59 contextos, y lo arregló daily-use-fixes (145). La segunda (2026-11-30 a 2026-12-06, con 0.98.1) cumplió los tres: 72 de 72 contextos de arranque con el resumen entero, `doctor` sin errores y 250 guardados sin ninguna falla, y 52 de 71 sesiones con su `session_summary`, contando también las que no guardaron nada (contadas sólo las que guardaron, como pide el criterio, `clawg metrics health` da 53 de 53 en los 7 días hasta el 2026-12-07). Se dio por cumplida con esa semana sola, porque la causa de la primera ya estaba arreglada, y queda vigilada con `clawg metrics health` (daily-health, 156). Tres de los 60 arranques de esa semana no recibieron contexto: uno con el daemon reiniciándose a propósito, uno con el daemon caído (anotado en [ideas.md](ideas.md#mejoras-propuestas)) y uno con la conexión del store ocupada, que despierta read-connections.

**Lo que sigue, en este orden:**

1. **Hecho:** [daily-health](changes/archive/2026-12-07-daily-health/plan.md) (156), archivado el 2026-12-07, que sale en 0.106.0. `clawg metrics health` da por semana los tres criterios de la meta cerrada y los arranques sin contexto; el cálculo es una función de `clawg-core` (`metrics::health::report`) que otro consumidor puede usar sin pasar por el comando.
2. **Hecho:** [memory-score-fusion](changes/archive/2026-12-07-memory-score-fusion/plan.md) (136), archivado el 2026-12-07, que sale en 0.108.0. El término BM25 queda en el código con peso 0, porque ningún peso cumplió la medición: lo que gana en las búsquedas reales y en las de identificador lo pierde en las preguntas en español con la respuesta en inglés y en tokens. Otra forma del cambio, que no sume el término cuando la pregunta y la memoria están en idiomas distintos, se puede medir con el barrido que quedó; abrirla es una decisión aparte.
3. **Hecho:** [lexical-common-terms](changes/archive/2026-12-08-lexical-common-terms/plan.md) (137), archivado el 2026-12-08, que sale en 0.109.0. El canal léxico deja fuera los términos comunes del idioma de la consulta, y con eso el peso BM25 de memory-score-fusion (136) queda en 0,1 por defecto, sumando sólo sobre el piso de coseno. En las búsquedas reales sube el nDCG@10 de 0,582 a 0,670 y baja los tokens de `search_memory`; pierde algunos primeros puestos en el cruce de idiomas. La persona lo eligió con esos números aunque la regla escrita antes de medir no lo permitía.
4. **Hecho:** [lexical-stemming](changes/archive/2026-12-08-lexical-stemming/plan.md) (139), archivado sin código el 2026-12-08. Las raíces en español y en inglés de cada término, buscadas como prefijo, se midieron sobre 0.109.0 en dos formas y se quitaron: sumadas al término empeoraron las búsquedas reales, porque las palabras generales pesaban más que el nombre o la fecha buscados, y una sola raíz por palabra no dejó ganancia.
5. [read-connections](changes/read-connections/exploration.md): despierta. Su condición se cumplió dos veces, el 2026-11-27 y el 2026-12-04: un `session-start` venció sus 3 s con la conexión del store ocupada (3,55 s de `db.probe_wait` el 2026-12-04), y el arranque quedó sin contexto. Empieza por medir y puede cerrar sin código.
6. [Almacenamiento](#almacenamiento-2-gb-a-fines-de-2029): proyectar otra vez después de las etapas 1 y 2 (`memory.db` de prod quedó en 512 MiB con 0.105.1) y decidir la meta antes de que abra la etapa 3.

Lo que no sirve a lo de arriba no se abre, aunque sea buena idea: va a [ideas.md](ideas.md). **Como mucho dos cambios abiertos a la vez**, sin contar los dormidos. Los cambios que no servían a la etapa anterior se cerraron sin código el 2026-11-22 (abajo).

## Cómo se ordena

1. **Lo que daña si se instala antes, va antes.** Un contexto malo inyectado en cada sesión es peor que no inyectar nada.
2. **Primero un repositorio real, después todos.** Lo que se instala a nivel usuario afecta a todos los proyectos, y Cursor también lee esa configuración.
3. **Los datos se tocan una sola vez y al final,** después de ensayarlos sobre una copia.
4. **Lo que sólo vale si un problema aparece, espera a que aparezca.** Esos cambios tienen su condición escrita abajo.

## Local o nube

**Va en local sólo si necesita** alguna de estas cosas:
- el store real o una copia, un export o las transcripciones de los clientes;
- un cliente instalado, como Cursor con sus ventanas;
- una conducta de Windows que el CI no reproduce, o medir contra una línea base de esa máquina;
- instalar o publicar, que hace la persona.

**Todo lo demás va en la nube:** lo que se prueba en Linux con el embedder falso y termina en un PR a `develop`. Lo que un cambio de nube no pueda comprobar queda en su `verify.md` como pendiente en local.

Una noche lleva como mucho una tarea local y dos de nube que no toquen los mismos archivos.

## Piloto (una semana de trabajo real, no una noche)

Se publica lo anterior y se instalan los hooks de Claude Code en un repositorio real con memorias importadas, con `clawg setup claude-code --local --profile prod` corrido en ese repositorio ([setup-local-hooks](changes/archive/2026-11-08-setup-local-hooks/proposal.md)), que escribe sólo su `.claude/settings.local.json`, junto con Cursor en el mismo repositorio. El `clawg setup claude-code` de usuario no se usa todavía, porque escribe a nivel usuario. La excepción es Cursor, que se conecta con `clawg setup cursor --profile prod`, porque esa es la prueba con Cursor real ([pendiente en prod](changes/archive/2026-11-04-client-setup-cursor/verify.md#pendiente-en-prod)). Esa instalación también es a nivel usuario y afecta a cada ventana de Cursor, no sólo a este repositorio. Los mismos hooks prueban el arranque real de session-start-context ([pendiente en prod](changes/archive/2026-11-04-session-start-context/verify.md#pendiente-en-prod)), y que una preferencia declarada a Claude Code entre al arranque de Cursor en el mismo proyecto ([preference-model](changes/archive/2026-11-06-preference-model/verify.md#pendiente-en-prod)). Con 0.78.0 instalado, Claude Code en una carpeta lee lo de antes, y un save sin proyecto se rechaza y el agente lo repite con `project_path` ([bridge-project-identity](changes/archive/2026-11-07-bridge-project-identity/verify.md#pendiente-en-prod)). Con 0.81.0 instalada y los dos `setup` corridos otra vez para tener el hook de cierre, el piloto cuenta sus sesiones ([session-usage](changes/archive/2026-11-11-session-usage/verify.md#pendiente-en-prod)): que `sessionStart` y `sessionEnd` de Cursor real traen el mismo `session_id` y con qué motivo cierra una conversación, si `resume` sigue la fila de la sesión o abre una de otro id, y el reporte de la semana (`clawg metrics sessions --by project`, `--by agent` y `--by day`). Ese reporte dice cuántas sesiones cierran con `idle` frente a las que cierran por hook, y con eso se decide si hace falta vigilar el proceso del cliente.

**Pasa si:**
- responde 10 preguntas reales cuya respuesta sólo está en el historial;
- al abrir una sesión, el contexto trae entero el resumen de la sesión anterior (lo arregló [conflicts-on-demand](changes/archive/2026-11-23-conflicts-on-demand/proposal.md), 141, archivado el 2026-11-23; falta medirlo con uso real, en su [verify](changes/archive/2026-11-23-conflicts-on-demand/verify.md#pendiente-en-local));
- `clawg doctor` no da errores y `ingest.failed` queda en 0;
- una memoria guardada desde Cursor aparece en Claude Code y al revés, en el proyecto correcto (sale del piloto: Cursor tuvo 0 sesiones en tres semanas);
- ninguna ventana se abre sola;
- la RAM es aceptable: el brazo B de ram-footprint-gates se cerró sin cambio el 2026-11-29, porque ningún día de la semana medida pasó su umbral (máximo 48 % de cargas por un `wake` sin usar; [daily-use-fixes](changes/archive/2026-11-29-daily-use-fixes/plan.md)).

## En la nube mientras corre el piloto

**Hecho:** [summary-on-stop](changes/archive/2026-11-23-summary-on-stop/plan.md) (142), archivado el 2026-11-23: cuando el agente de Claude Code termina un turno de una sesión que guardó algo sin `session_summary`, clawg se lo pide una sola vez y lo deja terminar. Queda en local, después de publicar, correr `clawg setup claude-code` otra vez y leer en `clawg metrics sessions` cuántas sesiones dejan resumen.

**Hecho:** [daily-use-fixes](changes/archive/2026-11-29-daily-use-fixes/plan.md) (145), archivado el 2026-11-29, que sale en 0.97.0. Arregla lo que mostró la primera semana de la meta: el resumen de la sesión anterior llegaba recortado en 14 de 59 arranques, y ahora el contexto se pide con lo que el hook deja de los 10.000 bytes y el resumen de 2.500 caracteres. Cursor con varias carpetas cuenta su sesión, los otros hooks dejan su renglón, `metrics sessions` cuenta los pedidos de resumen y deja afuera las revisiones, y `doctor` deja de avisar versiones vivas falsas. Medido en prod del 2026-11-30 al 2026-12-06: 72 de 72 contextos de arranque trajeron el resumen entero.

**Hecho:** [review-memory](changes/archive/2026-11-30-review-memory/plan.md) (146), archivado el 2026-11-30, que sale en 0.98.0. `clawg review` revisa a ciegas, sin el servidor de clawg, porque la memoria guarda el razonamiento de las sesiones que escribieron el cambio. El informe queda guardado en el proyecto revisado como hallazgos sin verificar, con el veredicto, el modelo y la sesión. El modelo y los tokens ya se registraban, y con ellos se calcula el precio. Queda en local, después de publicar, mirar en `clawg metrics sessions --with-reviews` un save y ninguna llamada por revisión.

**Hecho:** [review-model-picker](changes/archive/2026-12-04-review-model-picker/plan.md) (152), archivado el 2026-12-04. El selector salió en 0.97.0 y su último arreglo en 0.98.1. `clawg preferences set review-model` sin modelo ya no imprime cientos de líneas numeradas: en una terminal abre un selector que se recorre con las flechas, por familia, versión y modelo. Se validó con el uso en prod. En una terminal de Unix lo cubre sólo el CI.

**Hecho:** [usage-record](changes/archive/2026-12-04-usage-record/plan.md) (153), archivado el 2026-12-04, que sale en 0.100.0. Retoma lo que session-tokens dejó para la comparación de cursor-review: clawg guarda en `usage.db` cada respuesta de Claude Code con su modelo, sus tokens y su tiempo, y `clawg usage` lo reporta. Con los transcripts reales, el registro coincide con una cuenta independiente y la lectura cuesta 25 MiB de memoria sin empeorar las búsquedas. Queda, después de publicar, una semana de uso con el reporte comparado con los transcripts. Lo siguió [usage-undo](changes/archive/2026-12-06-usage-undo/plan.md) (154): que deshacer el borrado o la unión de un proyecto devuelva también su uso.

**Hecho:** [review-fallback](changes/archive/2026-12-04-review-fallback/plan.md) (155), archivado el 2026-12-04, que sale en 0.102.0. Cuando Cursor agota el uso de un grupo de modelos, `clawg review` sigue con el modelo del otro grupo en vez de terminar en error. Queda, después de publicar, una revisión real con el grupo externo agotado.

**Hecho:** [usage-undo](changes/archive/2026-12-06-usage-undo/plan.md) (154), archivado el 2026-12-06, que sale en 0.103.0. Deshacer la unión o el borrado de un proyecto devuelve también su uso en `usage.db`, no sólo sus memorias: unir y borrar anotan las filas que cambian, y deshacer devuelve las que siguen donde el cambio las dejó. El esquema sigue en 1, así que un clawg anterior sigue registrando. En uso real, deshacer una unión o un borrado y mirarlo con `clawg usage`.

**Hecho:** [cursor-review](changes/archive/2026-11-26-cursor-review/plan.md) (144), archivado el 2026-11-26, que sale en 0.96.0. Es una función nueva que la etapa no traía, pedida para aprovechar los modelos de una suscripción de Cursor en la revisión. `clawg review` lanza el CLI de Cursor como revisor: lee el código y la memoria del proyecto y no escribe. Su sesión queda registrada con sus llamadas, sus tokens, su modelo y su veredicto. Un cambio mediano lo revisa sólo `clawg review`, y uno grande `change-reviewer` y `clawg review` en paralelo. Contar los tokens de Claude Code, la otra mitad de la comparación, queda como un cambio aparte que retoma [session-tokens](changes/archive/2026-11-22-session-tokens/exploration.md).

[session-usage](changes/archive/2026-11-11-session-usage/proposal.md) (121), partes A, B, C y D, archivado el 2026-11-11, sale en 0.81.0 ([verify](changes/archive/2026-11-11-session-usage/verify.md)). Va ahora y no después del corte porque mide: lo que entre en una versión al empezar la semana deja contadas las sesiones del piloto. El conteo dice cuántas sesiones buscan, cuántas guardan, cuántas cierran con resumen y cuántas compactan, el dato que agent-eval y la parte B de session-lifecycle esperan para decidir. No toca `memory.db`, así que subir una versión durante el piloto no arriesga las memorias. La parte D entra en la misma versión: quien ya corrió `setup` lo corre otra vez para tener el hook de cierre. Lo que sólo se ve con los clientes del piloto pasó al párrafo del piloto. [store-boundary](changes/archive/2026-11-12-store-boundary/proposal.md) (104) se implementó en la nube durante el piloto, cuando session-usage, el otro cambio que tocaba `crates/clawg-cli/src/daemon/api.rs`, ya estaba en `develop`. Su PR entró a `develop` el 2026-11-12 y el cambio está archivado ese día, y sale en 0.84.0 ([verify](changes/archive/2026-11-12-store-boundary/verify.md)).

[verdict-on-replace](changes/archive/2026-11-12-verdict-on-replace/proposal.md) (128) se hizo en la nube: son textos del puente y sus tests, y no toca `memory.db`. Abarató cada sesión que guarda: sacó el pedido al modelo que sólo juzgaba pares `compatible`. Está archivado el 2026-11-12 y sale en 0.85.0 ([verify](changes/archive/2026-11-12-verdict-on-replace/verify.md)). Lo que sólo se ve con uso real, cuántos pedidos siguen juzgando y cuántos reemplazos se detectan, queda por medir en local sobre los transcripts de las semanas siguientes, después de correr `clawg setup` otra vez en cada cliente ([pendiente](changes/archive/2026-11-12-verdict-on-replace/verify.md#pendiente-en-prod)).

[agent-eval-sessions](changes/archive/2026-11-17-agent-eval-sessions/proposal.md) (129) fue acá porque mide y no toca el producto: cambia sólo `crates/clawg-eval`, que ningún binario publicado enlaza, y no abre `memory.db`. Está archivado el 2026-11-17 junto con el arnés que amplía, [agent-eval](changes/archive/2026-11-17-agent-eval/proposal.md) (96), y los dos salen en 0.88.0 ([verify](changes/archive/2026-11-17-agent-eval-sessions/verify.md)). Su campaña paga corrió en local, con tope de 30 USD, y decidió lo que se construye después: el relevo entre sesiones rinde bajo `a3` en el régimen medido, y la línea base de repeated-errors (131) quedó escrita ([la campaña](changes/archive/2026-11-17-agent-eval-sessions/verify.md#la-campaña)). Lo que quedó sin medir (la celda C de la escala, el relevo a 150.000 tokens o más y el `session_summary` que ningún brazo guardó) está en su [pendiente](changes/archive/2026-11-17-agent-eval-sessions/verify.md#pendiente-después-de-publicar).

[protocol-block](changes/archive/2026-11-17-protocol-block/proposal.md) (132) fue en la nube: el sello del bloque, `doctor`, el aviso de `session-start`, `--protocol` y el brazo `a3-short` se probaron en Linux con el embedder falso y no tocan `memory.db`. Fue ahora porque corrige un daño de cada sesión: el bloque viejo sigue pidiendo veredictos `compatible`, el 97 % de los `resolve_conflict`. Está archivado el 2026-11-17 y sale en 0.88.0 ([verify](changes/archive/2026-11-17-protocol-block/verify.md)). La campaña paga sobre las tareas largas de agent-eval-sessions (129) corrió con la regla ya fijada y dejó el valor por defecto del bloque en `full` ([la campaña](changes/archive/2026-11-17-protocol-block/verify.md#la-campaña)). Falta, después de publicar, probar el bloque en una máquina con la versión instalada y medir el efecto en las sesiones ([pendiente](changes/archive/2026-11-17-protocol-block/verify.md#pendiente-después-de-publicar)).

[repeated-errors](changes/archive/2026-11-19-repeated-errors/proposal.md) (131) está archivado el 2026-11-19 y sale en 0.90.0 ([verify](changes/archive/2026-11-19-repeated-errors/verify.md)). Para tener los dos hooks nuevos, quien instaló a nivel usuario corre `clawg setup claude-code --profile P` otra vez, con el mismo perfil con que instaló, y quien instaló en un proyecto con `--local`, como el piloto, corre `clawg setup claude-code --local --profile prod` en ese proyecto ([pendiente](changes/archive/2026-11-19-repeated-errors/verify.md#pendiente-después-de-publicar)).

[contract-diet](changes/archive/2026-11-20-contract-diet/proposal.md) (133) está archivado el 2026-11-20 y sale en 0.92.0 ([verify](changes/archive/2026-11-20-contract-diet/verify.md)). El ruido del generador de esquemas salió del contrato sin cambiar ninguna palabra que el agente lee: 1.856 caracteres menos en las 13 herramientas. El bloque `lean` es ahora el valor por defecto, sin la apertura, que dan las instrucciones del servidor. Quien instaló a nivel usuario con el bloque entero y sin elegir variante recibe el aviso del bloque al empezar cada sesión, hasta que `clawg setup claude-code --profile P` lo reescribe como `lean` ([pendiente](changes/archive/2026-11-20-contract-diet/verify.md#pendiente-después-de-publicar)). Quien eligió una variante con `--protocol` la conserva. Sacar las secciones del resumen espera a memory-links (134).

## Corte (una noche local)

La reimportación del historial se hizo el 2026-11-08, antes del piloto ([history-reimport](changes/archive/2026-11-12-history-reimport/verify.md#el-corte-en-prod)). El resto del corte se hizo el 2026-11-20:

- **Claude Code:** `clawg setup claude-code` sumó los hooks `PostToolUse` y `PostToolUseFailure` de repeated-errors (131). El servidor ya estaba registrado como hace falta, así que no hizo falta `--remove`.
- **Engram salió de Claude Code:** se desinstalaron su plugin y su marketplace, y su bloque de protocolo salió del `CLAUDE.md` de usuario.
- **El flujo SDD** de los skills de usuario guarda ahora en `openspec` por omisión: ya existe y no depende de una herramienta de memoria.
- **No se importa nada más de Engram:** lo que guardó después de la reimportación queda en su archivo y no pasa a clawg. Se eligió cortar sin otra importación, y desde el corte Engram ya no recibe escrituras. Por eso salen el último export de Engram y el `--dry-run` de `clawg import --from claude-code`.
- **Engram no queda de respaldo:** sin escrituras, dos semanas instalado no guardarían nada que clawg no tenga, y la vuelta atrás de lo que está en clawg son sus propias copias (`pre-import`, `pre-undo`) y `clawg import --undo`.
- **Cursor no se toca:** tuvo 0 sesiones en el piloto, así que ni `clawg setup cursor` ni sacarle el servidor de Engram tienen nada que medir.

El paso que quedaba abierto, capturar en `Stop`, se decidió el 2026-11-22: lo hace [summary-on-stop](changes/archive/2026-11-23-summary-on-stop/exploration.md) (142), arriba. `SubagentStop` sigue sin hook.

## Almacenamiento: 2 GB a fines de 2029

El directorio de `prod` pasó 1 GB. **La meta:** que a fines de 2029 el directorio entero, modelo incluido, quede en 2 GB o menos, sin borrar memorias, historial ni snapshots que hoy se conservan. Sin hacer nada, la proyección lineal da unos 5,5 GB con el ritmo promedio observado (1 GB en 249 días), y 20 a 23 GB si el ritmo de 17 a 20 MB por día que citaba la investigación es el de ahora. Una investigación sobre el esquema y sqlite-vec 0.1.9, que no vio el directorio, propuso nueve arreglos. Contrastados con el código, quedaron en las etapas de abajo; ninguno se descartó sin una alternativa.

**Cómo se proyecta.** Proyección = tamaño del directorio entero hoy (con `models/`, `metrics.db` y `logs/`, que se cuentan sólo ahí) + ritmo de los últimos 30 días de `db.file_bytes` (`db`, `wal` y `backups`) × los días hasta el 2029-12-31. Se calcula en el paso 0 y otra vez después de cada etapa, y decide si la siguiente abre. Las estimaciones de la tabla son de la investigación, no medidas: el paso 0 las reemplaza.

**El paso 0 se hizo el 2026-12-06** ([resultado](changes/archive/2026-12-06-store-compaction/exploration.md#resultado-2026-12-06-prod-con-clawg-0981)). El directorio pesa 6,13 GiB, no 1 GB: 4,62 GiB son snapshots, y `memory.db` (973 MiB) es en un 75 % el índice de docs. La proyección da de 14 a 26 GiB a fines de 2029. Abren las etapas 1 y 2; ninguna parte de la 5 abre. Con los snapshots de hoy conservados, la meta de 2 GB no se alcanza: hay que decidir la meta antes de que abra la etapa 3. Ese mismo día, a pedido de la persona, se borraron los 14 snapshots de `prod` (5 `manual` y 9 automáticos, del 2026-10-15 al 2026-11-08) después de escribir uno `manual` nuevo y comprobarlo, y el directorio bajó a 2,5 GiB. La persona aclaró que importa acercarse a la meta aunque no se cumpla exacta, y que todo lo de esta sección tiene que funcionar solo, sin un comando que haya que acordarse de correr.

| Etapa | Cambio | Abre si | Dónde | Proyección estimada a fines de 2029 después de la etapa |
|---|---|---|---|---|
| 0 | **Paso 0**: el peso de cada parte del directorio, la curva de `db.file_bytes`, el peso de cada tabla y la ocupación de cada `vec0` ([store-compaction](changes/archive/2026-12-06-store-compaction/exploration.md#paso-0-local-común-a-los-cambios-de-almacenamiento)) | siempre, primero | local: lee `prod` sin escribirlo y una copia de su base | la línea base real |
| 1 | **Hecho:** [store-compaction](changes/archive/2026-12-06-store-compaction/plan.md) (147), archivado el 2026-12-06, que sale en 0.104.0. El mantenimiento compacta las `vec0` con huecos y el FTS de docs y devuelve las páginas libres al disco; la base se convierte sola a `auto_vacuum = INCREMENTAL` en su primer arranque | abrió: `project_doc_vectors` al 39 % | nube; nada a mano sobre `prod` | medido sobre una copia: `memory.db` de 973 a 648 MiB sin correr nada |
| 2 | **Hecho, la parte A:** [docs-index-footprint](changes/archive/2026-12-06-docs-index-footprint/plan.md) (148), archivado el 2026-12-06, que sale en 0.105.0. El FTS de docs sin la copia del texto y bloques de 128 vectores, sin piso de 1,5 MB por raíz. La parte B, raíces cuya carpeta falta, queda con su puerta en [ideas.md](ideas.md#mejoras-propuestas) | abrió: 19 raíces y 126 MiB de texto copiado en el paso 0 | nube; nada a mano sobre `prod` | medido sobre una copia: `memory.db` 136,6 MiB más chica que con la etapa 1 sola (649 a 512 MiB) |
| 3 | [snapshot-footprint](changes/snapshot-footprint/exploration.md) (149): snapshots comprimidos. Su parte D (compresión del sistema de archivos sobre `backups/`) se puede aplicar desde ya, sin código | la proyección después de la 2 pasa 2 GB | nube; D, local | 1 a 2,5 GB |
| 4 | [vector-int8](changes/vector-int8/exploration.md) (150): vectores int8 con una escala propia, primero los de docs y después los de memorias. Su medición de calidad puede correr antes | la proyección después de la 3 pasa 2 GB, o se quiere bajar de la meta; y su `rag-eval --diff` pasa | la medición, local; el cambio, nube | 0,7 a 1,8 GB |
| 5 | [storage-extras](changes/storage-extras/exploration.md) (151): A sin vector en las revisiones viejas, B el hash en binario, C el log truncado en caliente | cada parte, con su puerta del paso 0 | nube | 0,1 a 0,2 GB menos entre las tres |
| — | Cuantizar el modelo a int8 (unos 470 MB a unos 120 MB), pospuesto en [ideas.md](ideas.md) | lo decide [tokenizer-footprint](changes/archive/2026-12-04-tokenizer-footprint/plan.md) (91, archivado) y se mide como un brazo de [embedder-bakeoff](changes/embedder-bakeoff/exploration.md) (97) | — | 0,35 GB menos fijos |

Las etapas 1 y 2 son las que más bajan el ritmo, porque sacan lo que crece sin que crezca lo guardado; desde ahí, el crecimiento queda atado a lo que se guarda de verdad (0,5 a 2 MB por día según la investigación). La 3 baja el multiplicador de las copias, y la 4 el costo de cada fila, también de las que ya existen. Con las etapas 1 a 4 la estimación queda debajo de la meta, y con el modelo cuantizado, alrededor de la mitad.

Todas tocan datos guardados salvo la parte C de la 5 y la D de la 3, así que siguen la regla 3: se ensayan sobre una copia antes de llegar a `prod`. Cuentan para el tope de dos abiertos, de a una etapa por vez.

## Dormidos: suben sólo si aparece su problema

Nadie los relee hasta que pase lo que los despierta.

| Cambio | Sube si |
|---|---|
| Un trie de Unigram compacto (idea sin carpeta: las [opciones medidas](changes/archive/2026-12-04-tokenizer-footprint/plan.md#lo-que-sigue-para-más-adelante) de tokenizer-footprint, 91, archivado; la fila en [ideas.md](ideas.md#mejoras-propuestas)) | La RAM del daemon molesta en uso real |
| [embedder-bakeoff](changes/embedder-bakeoff/exploration.md) | Aparece un modelo de embeddings candidato a reemplazar el actual |
| [model-reembed](changes/model-reembed/exploration.md) | Un modelo candidato pasa el umbral de embedder-bakeoff |
| [knn-prefilter](changes/knn-prefilter/proposal.md) | Las búsquedas en un proyecto chico traen poco o nada que sí está guardado. La fracción de filas ajenas es lo que decide la pérdida |
| [session-lifecycle](changes/session-lifecycle/exploration.md) | Dos sesiones en paralelo del mismo proyecto reciben el traspaso de la otra |
| [topic-key-warning](changes/topic-key-warning/proposal.md) | No sube: se cierra cuando aparezcan casos reales que verifiquen su criterio |

## Cerrados sin código el 2026-11-22

Sus exploraciones quedan en `changes/archive/2026-11-22-<nombre>/`, con su fila en el [índice del archivo](changes/archive/README.md) y el motivo en su `state.yaml`. Se reabre uno desde ahí si su problema aparece.

- **Mejorar el orden de la búsqueda:** docs-query-language (135); memory-score-fusion (136) se reabrió y se archivó el 2026-12-07 con el término en 0, lexical-common-terms (137) se reabrió y se archivó el 2026-12-08 con los dos encendidos, y lexical-stemming (139) se reabrió y se archivó sin código el 2026-12-08 (arriba). Se reabren si el piloto muestra búsquedas que no encuentran lo guardado. [search-real-queries](changes/archive/2026-12-07-search-real-queries/plan.md) (157) lo midió el 2026-12-07 con las búsquedas reales: 136, 137 y 139 pasan a su puerta con código; 136, el que más rescata, se midió y quedó con el término en 0. Abrir cada uno de los otros es una decisión aparte, bajo el tope de dos abiertos. 135, la parte de docs, no se midió.
- **Reorganizar el código sin cambiar lo que hace clawg:** storage-read-side (108), storage-write-side (109), search-index-ports (110) y storage-ports (111). La cadena de arquitectura ya hecha (store-boundary, memory-module-layout, core-use-cases y domain-types) queda como está.
- **Funciones o mediciones que la meta no pide:** memory-anchors (98), memory-links (134), project-groups (123), project-concept-map (125), project-architecture-map (126), synthesis-groups (138), stale-conclusions (140), session-tokens (122) y claude-code-plugin (120).

## Cómo se mantiene

- Al cerrar una noche, lo hecho sale de acá y lo que se cruzó se anota en la exploración de su cambio.
- Un cambio nuevo entra sólo si acerca la meta y hay lugar bajo el tope de dos abiertos. Si no, la idea va a [ideas.md](ideas.md) y no abre carpeta.
- Los prompts de cada noche no viven acá: son notas personales que apuntan a estos cambios.
