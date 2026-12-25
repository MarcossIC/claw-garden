# usage — Especificación

Fuente de verdad del comportamiento actual del registro de uso: qué modelo
corrió cada agente y con cuántos tokens, guardado en `<data>/usage.db`, cómo
lo llena el daemon a partir de los transcripts de Claude Code y de lo que
informa `clawg review`, y cómo se lee, se copia y se lleva a otra máquina
(`clawg usage`, `clawg backup`, `clawg doctor`). Las sesiones y sus
contadores siguen en [`specs/metrics`](../metrics/spec.md).

**Origen:** [usage-record](../../changes/archive/2026-12-04-usage-record/plan.md).

## Definiciones

- **Respuesta:** una respuesta del modelo, nombrada por el `message.id` que
  el cliente le da. Ocupa una o más líneas de un transcript.
- **Transcript:** un archivo JSONL de Claude Code, una línea por objeto:
  `<config>/projects/<carpeta>/<sesión>.jsonl` y
  `<config>/projects/<carpeta>/<sesión>/subagents/<agente>.jsonl`, donde
  `<config>` es `$CLAUDE_CONFIG_DIR` o `~/.claude`.
- **Pasada:** una lectura de los transcripts por el daemon
  (`crates/clawg-cli/src/daemon/usage.rs`).
- **Línea no reconocida:** una línea de respuesta que el lector no entiende:
  sin `message.id`, modelo, hora o `usage` objeto, o que no es JSON.
- **Llamada de clawg:** una llamada a una herramienta `mcp__clawg__*` o
  `mcp__clawg-dev__*`.
- **Petición:** una petición de Claude Code a un modelo, nombrada por su
  `request_id` (`req_…`), tal como la informa su telemetría en el evento
  `claude_code.api_request`. La línea `assistant` del transcript que la
  responde lleva el mismo valor en `requestId`.

## U1. Una respuesta se cuenta una vez

Dadas varias líneas con el mismo `message.id`, el lector MUST contar una
respuesta (`claude_code::read`). Dado un `message.id` en dos archivos,
`usage.db` MUST guardarlo una vez: la clave es el agente y el id, y una
respuesta ya guardada no se reemplaza. Un mensaje con modelo `<synthetic>`,
que el cliente escribe sin que responda un modelo, no es una respuesta.

## U2. Lo que se guarda de una respuesta

Cada respuesta MUST guardarse con su hora, el agente (`claude-code`, o el de
la sesión de una corrida que informa su uso), el modelo, el proyecto, la
sesión, el subagente, la máquina, la versión del cliente, la diferencia con
UTC de donde se registró y los tokens de entrada, salida, caché leída, caché
escrita y razonamiento. Una respuesta de un archivo de subagente, o una línea
`isSidechain` en el archivo de la sesión, MUST quedar marcada con su
subagente (`unknown` en el segundo caso). Un conteo que el cliente no
escribió MUST quedar sin dato, nunca 0; Claude Code no escribe el de
razonamiento. Una corrida de `clawg review` guarda los conteos tal como los
informa, y la revisión cuenta como 0 uno que Cursor no dio.

## U3. Nada que identifique a la persona

Ningún texto (de un prompt, una respuesta, una consulta o un resultado),
ninguna ruta, ningún `cwd` y ningún nombre de usuario o de máquina MUST
llegar a `usage.db`. Un id que no es de 1 a 128 caracteres ASCII visibles
sin separador de ruta no se guarda (`plain_id`); el agente de una corrida
que informa su uso queda como `other`. El id de un proyecto es el que clawg
ya le dio, que empieza por el nombre de su carpeta: es la excepción a lo de
arriba, porque ese nombre puede llevar el de una persona (una carpeta
`notas-de-ana`) y llega a `usage.db` como está. La máquina se nombra por un
id al azar de 32 caracteres hexadecimales, sacado al crear el archivo. De una
llamada de clawg se guardan su herramienta y los caracteres de su pedido y de
su respuesta, nunca su texto. Los archivos de origen se recuerdan por su
sesión y su subagente, no por su ruta.

## U4. Un archivo propio que no olvida

`usage.db` MUST ser un archivo aparte de `memory.db` y de `metrics.db`,
creado `0600` en Unix, con esquema 1 en `PRAGMA user_version`. Ninguna fila
MUST borrarse por antigüedad. Un archivo de un esquema más nuevo MUST
rechazarse sin tocarlo; uno que SQLite no reconoce MUST apartarse como
`usage.db.corrupt-<ms>` y crearse otro. Un clawg anterior no lo abre.

## U5. Los proyectos

El proyecto de una respuesta es el que clawg ya conoce para la carpeta de la
sesión, después de cualquier unión, y MUST quedar vacío si ningún proyecto
registró esa carpeta o si está borrado; leer el uso MUST NOT registrar un
proyecto (`usage::projects::project_of_folder`). Al unir un proyecto con
otro, sus filas MUST pasar al que queda; al borrarlo, sus filas MUST quedar
sin proyecto. Una subcarpeta declarada de un repositorio no se distingue:
sus sesiones van al proyecto del repositorio. Una corrida cuya sesión se
registró para un proyecto que después se borró MUST guardarse sin proyecto.

Unir y borrar MUST anotar, en la misma transacción, cada fila que cambian,
con el proyecto que tenía y el número de la unión o del borrado en
`memory.db` (`project_change`). Anotar un número que ya tiene filas
anotadas MUST reemplazarlas: un `memory.db` restaurado de una copia vuelve a
dar números que ya se usaron. Deshacer una unión MUST devolver al origen las
filas anotadas como suyas que siguen en el destino; deshacer un borrado MUST
devolver al proyecto las filas anotadas como suyas que siguen sin proyecto.
Lo que el destino recibió después de la unión, lo que se registró mientras el
proyecto estaba borrado y una fila que pasó a otro proyecto después MUST
quedar donde están. Un deshacer en seco o rechazado MUST NOT tocar
`usage.db`. El daemon MUST responder una unión, un borrado o un deshacer
después de que su escritura en `usage.db` terminó, así un deshacer que se
pide después encuentra lo que anotó su unión o su borrado. La tabla se suma al esquema 1: un archivo que no la tiene MUST
abrirse con sus filas y recibirla.

Las filas de `api_request` (U11) MUST anotarse con un tipo propio
(`merge_request`, `delete_request`). Un clawg anterior a esa tabla deshace un
cambio devolviendo las filas que conoce y olvidando todo lo anotado con
`merge` o `delete`: con el tipo propio, las peticiones siguen anotadas. Al
arrancar, el daemon MUST devolver lo que quedó anotado de cada unión o borrado
que `memory.db` tiene como deshecho (`usage::projects::undone_changes`,
`UsageDb::settle_undone`), en el orden en que se deshicieron, y en un empate
los borrados antes que las uniones, salvo que el proyecto se haya vuelto a
unir o a borrar.

## U6. La pasada

El daemon MUST hacer una pasada al arrancar, cada minuto y al cerrarse una
sesión. Cada pasada:

- MUST leer de cada archivo sólo lo que creció desde la anterior;
- MUST leer sólo líneas enteras: una última línea a medias espera a la
  pasada siguiente;
- MUST leer entero, sin duplicar, un archivo que se achicó;
- MUST leer a lo sumo 32 MB entre todos los archivos (`PASS_BUDGET`), salvo
  una sola línea más larga que eso, que se lee entera;
- MUST escribir lo de cada archivo en una transacción, junto con hasta dónde
  lo leyó, y terminar entre dos archivos cuando el daemon se apaga.

Las líneas no reconocidas MUST contarse, una vez cada una, con la versión
del cliente que las escribió, y la pasada que leyó algo y termina entera
MUST quedar marcada como la última: una pasada sin nada nuevo no la
reemplaza, así el aviso de U10 dura hasta que llegue lo próximo.

## U7. `CLAWG_METRICS=off` y `clawg review`

Con `CLAWG_METRICS=off`, el daemon MUST NOT crear ni escribir `usage.db`;
`clawg usage import` lo escribe igual, porque la persona lo pidió. El cierre
de una sesión que informa su uso, como lo manda `clawg review`, MUST quedar
en el registro como una respuesta de su sesión, con su agente, su proyecto,
su modelo y sus tokens. Cada ronda de una revisión reanudada MUST quedar
como otra respuesta: su id es el de la sesión y la hora en que terminó.

## U8. El reporte

`clawg usage [--by day|hour|weekday|model|agent|project|machine|session]
[--since Nd|Nh] [--profile P]` MUST leer `usage.db` sin el daemon y dar en
JSON, por grupo y en total, las respuestas, las de subagentes, los tokens por
tipo, el tiempo activo y las llamadas de clawg, y las líneas no reconocidas
por versión del cliente (`usage/report.rs`):

- un tipo de token sin dato en ninguna respuesta MUST salir `null`, y cada
  tipo MUST decir cuántas respuestas no lo tenían;
- dos respuestas de una sesión a 5 minutos o menos MUST contar el tiempo
  entre ellas como activo, y un hueco mayor MUST NOT contar;
- dos sesiones a la vez MUST contar su tiempo compartido una vez en el total;
- por día, hora o día de la semana, el tiempo MUST repartirse en cada hora
  local, así que una sesión que cruza la medianoche va a cada día;
- los tokens de las llamadas de clawg MUST salir como estimados, los
  caracteres entre 4, y el reporte MUST decirlo;
- el costo MUST salir en `cost_usd_micros`, por grupo y en total, como lo
  estima la telemetría de Claude Code (U11), y el reporte MUST decir que es
  una estimación (`cost`). Una respuesta del transcript MUST tomar el costo
  de la petición que respondió, por `requestId`, y contarse una sola vez;
  una petición sin línea del transcript MUST contarse como una respuesta
  propia, con sus tokens, el proyecto de su sesión y su costo; una respuesta
  sin petición MUST contar su costo como desconocido (`unknown_responses`),
  nunca como 0.

Sin `usage.db`, MUST salir con 1 nombrando `CLAWG_METRICS=off`, sin crear
nada.

## U9. Copias y traslados

- `clawg usage export <FILE>` MUST escribir una copia del registro, `0600` en
  Unix, en un archivo que no existe todavía.
- `clawg usage import <FILE>` MUST sumar lo que la copia tiene y el registro
  no, cada fila con la máquina donde se registró, y decir cuánto sumó;
  importar dos veces MUST NOT sumar filas. Lo anotado de las uniones y los
  borrados MUST NOT importarse: sus números son los de la base de memorias
  del perfil de origen. Un archivo que no es una copia del
  registro, o de un esquema más nuevo, MUST rechazarse.
- Una exportación importada en otro perfil sin respuestas registradas MUST
  dar el mismo reporte. En un perfil que ya tiene las suyas, el reporte
  suma las dos, como dice el punto anterior.
- `clawg backup` MUST escribir, junto a la copia de `memory.db`, la de
  `usage.db` con el mismo nombre cambiando `memory-` por `usage-`, y nombrarla
  en stderr; stdout sigue siendo la ruta de la copia del store. Esa copia
  MUST poder importarse con `clawg usage import`. Un registro de un esquema
  más nuevo no se copia, lo dice en stderr, y la copia del store sale igual
  con 0.
- `clawg restore` MUST NOT tocar `usage.db`.

## U10. `doctor`

Si la última pasada encontró líneas no reconocidas, `clawg doctor` MUST
avisarlo (`usage_record`, `warn`, `unread_responses`) con la versión del
cliente que las escribió y cuántas son. Sin `usage.db` no da ningún hallazgo.

## U11. La telemetría de Claude Code

Claude Code manda su telemetría por OpenTelemetry (OTLP `http/json`) a
`POST /otlp/v1/logs` del daemon (`crates/clawg-cli/src/daemon/api/otlp.rs`):

- un pedido MUST traer `Authorization: Bearer <secreto>`, con el secreto de
  `<data>/otlp-token`, y sin él, con otro o sin ese archivo MUST responder
  401 sin guardar nada; el token de la API no lo abre;
- un cuerpo que no es `application/json`, o con un `Content-Encoding` que no
  es `identity`, MUST responder 415, y uno que no es JSON de logs, 400.
  `resourceLogs`, `scopeLogs` y `logRecords` MUST ser listas: ausentes o
  `null` valen como vacías, y con otro tipo el pedido MUST responder 400;
- si el registro está encendido y no se pudo abrir, o la escritura falla,
  MUST responder 503 con `retryable`, que un exportador OTLP reintenta. Con
  el registro apagado (`CLAWG_METRICS=off`) MUST responder 200: no hay nada
  que guardar;
- de cada registro `claude_code.api_request` MUST guardarse una fila en la
  tabla `api_request`, con su `request_id`, la sesión, el modelo, los cuatro
  tokens, `cost_usd_micros` (o `cost_usd` en millonésimas, cuando falta),
  `query_source` tal como llega, la hora del evento, la máquina y el proyecto
  con que la sesión se registró en el daemon. De una sesión que ya terminó,
  o que un daemon recién arrancado todavía no volvió a oír, el proyecto MUST
  salir de su fila en el registro de sesiones, que sigue las uniones y los
  borrados (`SessionLog::project_of`); sin registro ni fila, ninguno. El
  proyecto MUST resolverse con `usage.db` ya tomada para escribir: una unión o
  un borrado que llega a la vez mueve la fila o es lo que la fila ya lee;
- de un registro MUST NOT guardarse ningún otro atributo: ni `user.email`,
  `user.account_uuid`, `user.account_id`, `user.id`, `organization.id`, el
  plan, el prompt ni la respuesta. Los registros de otros eventos MUST
  ignorarse (`usage::otlp`);
- un `request_id` ya guardado MUST NOT guardarse otra vez.

La pasada (U6) MUST anotar el `requestId` de cada respuesta en
`response_request`, en la misma transacción que la respuesta. Unir, borrar y
deshacer (U5) mueven las peticiones como mueven las respuestas, y `clawg
usage import` las suma cuando la copia las tiene; una copia de antes de ellas
importa como siempre.

## Límites

- El formato de los transcripts es interno de Claude Code y cambia entre sus
  versiones; por eso U6 cuenta lo que no reconoce y U10 lo avisa.
- La primera pasada sólo alcanza lo que el cliente no borró todavía (por
  defecto, 30 días).
- Las sesiones de Cursor en el editor quedan sin dato: sus hooks no dan
  tokens.
- Dos transcripts con el mismo id de sesión comparten hasta dónde se leyeron:
  si los dos existen a la vez, cada pasada relee uno de ellos. Claude Code
  guarda cada sesión en un archivo con su propio id, y en los transcripts
  medidos ningún id se repetía entre carpetas.
- La pasada resuelve el proyecto de cada carpeta antes de escribir: una
  unión o un borrado que llega entre los dos momentos deja las filas de esa
  pasada con el id del proyecto anterior.
- La telemetría que llega después de reiniciar el daemon, de una sesión que
  terminó antes, se guarda sin proyecto: el registro de sesiones sólo recupera
  las que quedaron abiertas.
- Un clawg anterior a la anotación abre el archivo y la ignora: lo que ese
  clawg una o borre queda sin anotar, y deshacerlo después devuelve las
  memorias pero no el uso.
- Una escritura en `usage.db` que falla al unir, borrar o deshacer queda en
  el log como `warn` y no cambia la respuesta: la operación ya está en
  `memory.db`, y responderla como fallida invitaría a repetirla. La
  transacción de esa escritura no deja nada, así que esas filas quedan como
  con un clawg anterior a la anotación. Un deshacer que falló así se completa
  en el arranque siguiente (U5).
- Un proyecto borrado que vuelve por un save, sin deshacer el borrado, no
  recupera su uso.
- Lo anotado de un borrado que se purgó queda en `project_change`, aunque ese
  borrado ya no se puede deshacer.
