# Claw Garden

Memoria local para agentes de código. Claw Garden guarda, clasifica y recupera memorias y contexto, y se los sirve a un agente (hoy Claude Code) mediante un daemon HTTP local y un puente MCP por stdio. Todo corre en tu máquina: SQLite para el almacenamiento y embeddings ONNX para la búsqueda semántica.

## Contenido

- [Instalar desde un release](#instalar-desde-un-release)
- [Actualizar](#actualizar)
- [Instalar en Windows](#instalar-en-windows)
- [Comprobar que funciona](#comprobar-que-funciona)
- [Ver lo que se guarda](#ver-lo-que-se-guarda)
- [Conectarlo a Claude Code](#conectarlo-a-claude-code)
- [Conectarlo a Cursor](#conectarlo-a-cursor)
- [Otros clientes MCP](#otros-clientes-mcp)
- [Si algo falla](#si-algo-falla)
- [Desinstalar](#desinstalar)
- [Referencia](#referencia)

## Instalar desde un release

Cada versión se publica en [GitHub Releases](https://github.com/MarcossIC/claw-garden/releases) con dos binarios sin comprimir (`clawg-x86_64-pc-windows-msvc.exe` y `clawg-x86_64-unknown-linux-gnu`), el script `install.ps1`, la lista `SHA256SUMS` y su firma `SHA256SUMS.minisig`.

El binario lleva adentro ONNX Runtime, el motor que calcula los embeddings, enlazado de forma estática. No es una build de Microsoft: es la que compila [pyke](https://ort.pyke.io/setup/linking), que `ort` baja de `cdn.pyke.io` al compilar y verifica contra el SHA-256 que `ort-sys` fija para cada plataforma.

### Windows

Hace falta el **Microsoft Visual C++ Redistributable (x64)**. El script comprueba que esté, y si falta te dice dónde bajarlo (<https://aka.ms/vs/17/release/vc_redist.x64.exe>) sin instalar nada. En una PowerShell:

```powershell
irm https://github.com/MarcossIC/claw-garden/releases/latest/download/install.ps1 | iex
```

El script baja el binario del último release, lo compara con `SHA256SUMS` y, si no coincide, se detiene sin tocar nada. Después hace lo mismo que se cuenta en el [paso 4](#paso-4-instalar) de más abajo: instala en `%LOCALAPPDATA%\Programs\clawg`, agrega esa carpeta al PATH del usuario y renombra el binario anterior a `clawg.exe.old-<fecha>`. Abrí una terminal nueva al terminar.

El hash de `install.ps1` prueba que lo que bajaste es el archivo publicado, no quién lo publicó. Para comprobar la autoría, verificá la firma como se explica en [Verificar lo que bajaste](#verificar-lo-que-bajaste).

**SmartScreen y Smart App Control.** El `.exe` no está firmado con un certificado Authenticode. Si lo bajás con el navegador, SmartScreen puede mostrar "Windows protegió su equipo" (*Más información*, *Ejecutar de todas formas*); el script lo baja con `Invoke-WebRequest`, que no marca el archivo como descargado de internet. Smart App Control (Windows 11) puede bloquear un ejecutable sin firma de confianza, y ese bloqueo no se salta desde el script: o lo desactivás, o [compilás desde el código fuente](#instalar-en-windows).

### Linux

Bajá el binario y su lista de hashes, verificalos y ponelo en tu PATH:

```bash
base=https://github.com/MarcossIC/claw-garden/releases/latest/download
curl -fLO "$base/clawg-x86_64-unknown-linux-gnu"
curl -fLO "$base/SHA256SUMS"
sha256sum --check --ignore-missing SHA256SUMS
install -m 755 clawg-x86_64-unknown-linux-gnu ~/.local/bin/clawg
```

El binario se construye en Ubuntu 24.04 y pide **glibc 2.39** o más nueva: Ubuntu 24.04, Debian 13 o Fedora 40 en adelante (`ldd --version` te dice la tuya). No enlaza OpenSSL. Sólo x86_64.

### Verificar lo que bajaste

Los hashes de `SHA256SUMS` están firmados con [minisign](https://jedisct1.github.io/minisign/). Las claves públicas viven en el repositorio, en `release/minisign.pub` (la de uso) y `release/minisign-next.pub` (la de respaldo). Con `minisign` instalado:

```bash
curl -fLO "$base/SHA256SUMS.minisig"
curl -fLO https://raw.githubusercontent.com/MarcossIC/claw-garden/main/release/minisign.pub
minisign -Vm SHA256SUMS -p minisign.pub
sha256sum --check --ignore-missing SHA256SUMS
```

La firma lleva un comentario con la versión (`clawg vX.Y.Z SHA256SUMS`). Cada release lleva además una atestación de procedencia de GitHub: `gh attestation verify <archivo> --repo MarcossIC/claw-garden`.

### Si una clave de firma se compromete

La clave privada de uso está cifrada con contraseña y sólo existe como secreto del entorno `release` de GitHub Actions, que se limita a la rama `main`. La clave de respaldo se guarda fuera de GitHub y está en el repositorio desde el primer release.

- **Si se pierde o se filtra la de uso**, se publica un release firmado con la de respaldo que ya no lista la clave comprometida.
- **Lo que la clave de respaldo no hace:** no protege a los binarios que no se actualicen. Siguen aceptando la clave filtrada hasta que instales un release cuya lista ya no la tenga, y quien tenga esa clave puede firmar un `SHA256SUMS` que ellos acepten. Mientras tanto, desconfiá de cualquier release que no hayas visto anunciado en el repositorio.
- Si se compromete la de respaldo, se publica un release firmado con la de uso que la saca de la lista.

## Actualizar

Un `clawg` instalado desde un release se actualiza solo, y sólo cuando se lo pedís: el daemon nunca consulta nada por su cuenta.

```
clawg update --check    # dice si hay una versión nueva; sale con 100 si la hay, 0 si estás al día y 1 si falla
clawg update            # la instala
```

`clawg update` baja el binario del último release junto al instalado, verifica la firma de `SHA256SUMS` con las claves del binario y el hash del archivo, y comprueba que el nuevo diga la versión esperada. Hasta ahí no toca nada: si algo falla, el binario, el daemon y tus memorias quedan como estaban. Después detiene el daemon (si había uno), aparta el binario actual como `clawg.exe.old-<fecha>` (`clawg.old-<fecha>` en Linux), pone el nuevo y arranca su daemon en el mismo puerto. Si no había daemon, no arranca ninguno.

- **Si el daemon nuevo no arranca**, vuelven el binario anterior y su daemon, y `clawg update` sale con 1 explicando por qué.
- **Si el daemon nuevo alcanzó a migrar el store y el anterior ya no lo abre**, `clawg update` restaura el snapshot `pre-migration` que escribió ese arranque y devuelve el binario anterior. El store migrado queda guardado como `pre-restore` en `backups`, así que nada se destruye. Si el restore también falla, queda instalado el binario nuevo (el único que abre ese store) y el informe dice dónde está cada archivo y qué comandos correr.
- **Si el store tiene migraciones pendientes**, el daemon nuevo escribe antes un snapshot `pre-migration` en `backups` y el informe final nombra su ruta. Volver a la versión anterior después de migrar significa restaurarlo, y se pierde lo que se guardó desde entonces.
- **Los editores abiertos** siguen con el puente anterior hasta que los reinicies; el puente abierto igual alcanza al daemon nuevo.

`clawg update` se niega, y dice por qué, en un build de desarrollo, en uno compilado a mano (no lleva la marca de un release) y en uno que corre dentro de un directorio `target` de cargo: esos se actualizan con git y cargo. En Linux no usa `sudo`: si no podés escribir donde está el binario, falla antes de bajar nada.

### Volver atrás a mano

Si querés volver a la versión anterior después de una actualización:

```
clawg stop --profile prod
```

Poné de nuevo el binario anterior en su nombre: renombrá `clawg.exe.old-<fecha>` (la carpeta de instalación es la de `clawg doctor`) a `clawg.exe`. Si la actualización migró el store, restaurá el snapshot de antes con ese binario:

```
clawg restore ~/.clawg/backups/memory-<fecha>-pre-migration.db --profile prod
```

`clawg restore` guarda el store actual como `pre-restore` antes de reemplazarlo. El siguiente comando que necesite el daemon lo arranca.

## Instalar en Windows

Esta sección compila desde el código fuente, por si preferís no usar el binario de un release o querés probar un cambio. Un script lo instala sólo para tu usuario, sin permisos de administrador. Son cinco pasos. Los comandos van en **PowerShell**.

### Paso 1. Instalar lo necesario

Necesitás tres cosas:

1. **Git**: <https://git-scm.com>.
2. **Rust**, con `rustup`: <https://rustup.rs>. Aceptá la opción por defecto, que instala el toolchain **MSVC**.
3. **Build Tools de Visual Studio**, con el componente **"Desarrollo para escritorio con C++"**. Si no lo tenés, `rustup` te lo pide al instalar.

Después comprobá que tenés el toolchain MSVC:

```powershell
rustup toolchain list
```

La lista tiene que incluir una línea `stable-x86_64-pc-windows-msvc`.

- **Si está en la lista**, seguí al paso 2.
- **Si no está**, instalalo y seguí:

```powershell
rustup toolchain install stable-x86_64-pc-windows-msvc
```

> **Por qué MSVC y no GNU:** el runtime de ONNX (`ort`) sólo trae binarios para el toolchain MSVC. Con el toolchain GNU la compilación falla con `ort does not provide prebuilt binaries for the target x86_64-pc-windows-gnu`.

### Paso 2. Descargar el código

```powershell
git clone <URL-del-repositorio> claw-garden
cd claw-garden
```

### Paso 3. Compilar

Primero comprobá qué `rustc` encuentra tu PATH:

```powershell
Get-Command rustc -All
```

- **Si la primera línea es `C:\Users\<tu-usuario>\.cargo\bin\rustc.exe`** (el de `rustup`), compilá:

  ```powershell
  rustup run stable-x86_64-pc-windows-msvc cargo build --release -p clawg-cli
  ```

- **Si la primera es otra**, por ejemplo `C:\msys64\mingw64\bin\rustc.exe`, hay otro Rust delante del de `rustup`. Seguí [Si tenés dos Rust instalados](#si-tenés-dos-rust-instalados).

Tarda unos minutos la primera vez y necesita internet. Al terminar existe el archivo `target\release\clawg.exe`.

`rustup run stable-x86_64-pc-windows-msvc` compila con el toolchain MSVC aunque tu toolchain por defecto sea otro, y sin cambiarlo. Lo que no hace es esquivar el PATH: el `cargo` que lanza busca `rustc` en el PATH y usa el primero que encuentra. Por eso la comprobación va antes.

#### Si tenés dos Rust instalados

Pasa cuando otro Rust, normalmente el de MSYS2, está antes que `rustup` en el PATH. Ese `rustc` es GNU, y la compilación falla con alguno de estos errores:

- ``could not find native static library `onnxruntime`, perhaps an -L flag is missing?``
- `E0514` / `compiled by an incompatible version of rustc`

`rustc -vV` lo confirma: dice `Built by MSYS2 project` o `host: x86_64-pc-windows-gnu`. Un `cargo clean` solo no lo arregla, porque la próxima compilación vuelve a usar el mismo `rustc`.

**Si no usás el Rust de MSYS2 para otra cosa**, desinstalalo desde la terminal de MSYS2:

```bash
pacman -R mingw-w64-x86_64-rust
```

Después abrí una PowerShell nueva y comprobá que `Get-Command rustc -All` muestre sólo el de `.cargo\bin`. Antes de compilar, borrá lo que haya quedado compilado con el otro `rustc`:

```powershell
rustup run stable-x86_64-pc-windows-msvc cargo clean --release
rustup run stable-x86_64-pc-windows-msvc cargo build --release -p clawg-cli
```

**Si lo necesitás**, decile a `cargo` qué `rustc` usar con la variable `RUSTC`, que tiene prioridad sobre el PATH. Todo en una línea:

```powershell
$env:RUSTC = rustup which rustc --toolchain stable-x86_64-pc-windows-msvc; rustup run stable-x86_64-pc-windows-msvc cargo clean --release; rustup run stable-x86_64-pc-windows-msvc cargo build --release -p clawg-cli
```

La variable vale sólo para esa ventana de PowerShell: si compilás desde otra, repetí la línea.

### Paso 4. Instalar

El script de instalación busca `clawg.exe` **al lado de sí mismo**, así que primero se copia ahí:

```powershell
Copy-Item target\release\clawg.exe scripts\clawg.exe; powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```

Al terminar muestra la versión instalada (`clawg` y el número) e `Installed to ...`.

El script:

- copia `clawg.exe` a `%LOCALAPPDATA%\Programs\clawg`;
- agrega esa carpeta al PATH **de tu usuario** (no toca el del sistema);
- si ya había un `clawg` instalado, detiene su daemon y **renombra** el binario viejo a `clawg.exe.old-<fecha>` en vez de sobrescribirlo. Windows no deja sobrescribir un `.exe` que otro programa tiene abierto (un antivirus, el indexador o una sesión de Claude Code), pero sí renombrarlo. Esos `.old` se borran solos en la próxima instalación, o podés borrarlos a mano;
- se niega a continuar si hay otro `clawg` que taparía al nuevo, y al final comprueba que una terminal nueva resuelva `clawg` al archivo recién instalado.

El script no está firmado; por eso se lanza con `-ExecutionPolicy Bypass`, que vale sólo para ese comando. Es corto: podés leerlo antes en `scripts\install.ps1`.

Opciones del script, por si las necesitás:

- `-InstallDir <ruta>`: instalar en otra carpeta.
- `-SkipPath`: no tocar el PATH.
- `-RemoveLegacy`: desinstalar en silencio una instalación vieja de "Claw Garden" antes de instalar.

### Paso 5. Abrir una terminal nueva

El PATH actualizado sólo lo ven las terminales abiertas **después** de instalar. Cerrá la actual y abrí otra. Seguí con [Comprobar que funciona](#comprobar-que-funciona).

> **¿Linux o macOS?** El script y `clawg path` son sólo para Windows. En Linux x86_64 usá el binario del release ([Linux](#linux)); en otras plataformas podés compilar con `cargo build --release -p clawg-cli` y poner `target/release/clawg` en tu PATH a mano, pero esa ruta no está probada.

## Comprobar que funciona

En la terminal nueva, corré estos tres comandos uno por uno.

**1. La versión**

```powershell
clawg --version
```

Imprime `clawg` y la versión instalada. Si dice que no reconoce el comando, no abriste una terminal nueva o el PATH no se actualizó.

**2. El diagnóstico**

```powershell
clawg doctor
```

Muestra en JSON qué archivos `clawg.exe` encuentra tu PATH y, en `checks`, cada cosa que revisó del directorio de datos y de la base: la versión del esquema, el modelo con que se calcularon los vectores, la edad del último backup, los saves que fallaron, las reglas del estado de las memorias y el registro en Claude Code. Cada hallazgo dice su gravedad (`ok`, `info`, `warn`, `error`), la evidencia (ids, conteos y rutas, nunca el texto de una memoria) y, si lo hay, el comando que lo resuelve. Termina con código `1` sólo si hay un `error` (por ejemplo, otra copia que tapa la que acabás de instalar) y con `0` en otro caso. Lee la base sin escribir nada ni tomar el lock, así que se puede correr cuando quieras, con el daemon corriendo o no.

**3. El estado del daemon**

```powershell
clawg status
```

Recién instalado, lo normal es que diga `"running": false` y termine con código `1`: todavía nadie arrancó el daemon.

### Probar el daemon a mano

Abrí **dos** terminales. En la primera:

```powershell
clawg serve
```

Dejala abierta. En la segunda:

```powershell
clawg status
```

Ahora debería decir `"running": true`. La primera vez, el modelo de embeddings se descarga en segundo plano desde Hugging Face (una sola vez, necesita internet): mientras tanto el daemon ya responde, pero la búsqueda semántica todavía no está lista. Repetí `status` y vas a ver el modelo pasar de `loading` a `ready`; suele tardar entre 3 y 15 segundos.

Para detenerlo:

```powershell
clawg stop
```

Si lo usás desde Claude Code no hace falta arrancarlo a mano: `clawg mcp` lo lanza solo cuando no hay uno corriendo.

## Ver lo que se guarda

`clawg memories` es un visor de sólo lectura para comprobar qué guardaron los agentes. **Necesita un daemon corriendo** (no lo arranca solo) y no modifica nada.

Los cuatro comandos:

```powershell
clawg memories stats                # cuántas memorias hay, agrupadas por tipo, tier, estado, agente y proyecto
clawg memories list                 # las más recientes primero (20 por defecto)
clawg memories search "base de datos"   # busca; todas las palabras deben aparecer
clawg memories show 12              # una memoria completa, con todos sus metadatos
```

El número de `show` es el `id` que aparece en `list` y `search`.

`clawg memories list --deleted` lista las memorias borradas, la última borrada primero. Una borrada vuelve con `clawg undelete <id>`, también con el daemon corriendo: se busca de nuevo como antes de borrarla. No vuelve si después se guardó el mismo texto (ya está esa copia), ni si otra memoria viva del mismo agente y proyecto tiene hoy su misma `topic_key` (ya hay una versión vigente de ese tema), ni si tiene un secreto (`clawg secrets` la lista y `clawg purge` la borra del todo).

Se pueden agregar estos filtros a `list` y `search`:

- `--here`: sólo las memorias del proyecto del directorio actual.
- `--project <ID>` y `--agent <ID>`: filtran por proyecto o por agente.
- `--type <T>`: filtra por tipo de memoria.
- `--tier <1|2|3>`: 1 es caliente, 2 tibia, 3 fría.
- `--status <active|disputed|superseded>`: estado del ciclo de vida.
- `--limit <N>` y `--offset <N>`: paginado; `--limit` va de 1 a 100.
- `--json`: salida en JSON, para scripts.

Detalles útiles:

- La búsqueda ignora mayúsculas y acentos: `configuracion` encuentra `configuración`.
- `show` muestra una memoria por su id. Las trayectorias y las habilidades de las versiones anteriores son memorias de tipo `semantic_fact` desde que el daemon abre la base con esta versión, cada una con otro id: se encuentran con `clawg memories search`, y `--kind episodic` o `--kind procedural` es un error que lo dice.
- Un texto largo se guarda partido en fragmentos, y el visor los muestra como filas separadas.

### Llevar memorias a otro perfil o a otra máquina

`clawg export` escribe las memorias en un archivo de texto, una por línea (JSON Lines), con sus fechas, accesos, estado y vínculos. Funciona con el daemon corriendo o sin él, y no modifica nada:

```powershell
clawg export --out memorias.jsonl                      # todas las vivas
clawg export --out repo.jsonl --project C:\code\repo --include-deleted   # un proyecto, también las borradas
clawg export --out memorias.md --format markdown       # una vista para leer, que import no lee
```

El archivo tiene el texto de las memorias tal como está guardado: sólo lo puede leer su dueño, y `clawg secrets` lista las que tienen un secreto. Las memorias que todavía esperan en el outbox no viajan.

`clawg import` las trae a otro perfil a través de su daemon, que tiene que estar corriendo y las vuelve a embeber. Antes de escribir guarda un snapshot `pre-import` en `backups`, que `clawg restore` devuelve:

```powershell
clawg import repo.jsonl --dry-run --profile dev                       # qué traería, sin escribir nada
clawg import repo.jsonl --map-root /work/repo=C:\code\repo --profile dev   # el proyecto vive en otra ruta acá
clawg import memorias.jsonl --agent claude-code --profile dev         # todas bajo otro agente
```

Mientras corre, `clawg import` muestra por stderr la fase y los contadores (en una terminal, o con `--follow`). Ctrl-C la para en un punto seguro y dice qué alcanzó a escribir, con su `clawg import --undo N`; un segundo Ctrl-C sale sin esperar. Cerrar o matar el comando no la para: sigue en el daemon, y `clawg status` la muestra.

Importar dos veces el mismo archivo no agrega nada. Una memoria cuyo texto ya está vivo acá no se duplica, y una cuya `topic_key` ya tiene una versión viva acá queda reemplazada por esa. El reporte dice cuántas trajo por tipo, estado y proyecto, y cuáles no pudo traer y por qué.

Cada importación que escribe algo tiene un número, que el reporte nombra. `clawg import --undo N` la deshace días después sin perder lo guardado desde entonces: borra para siempre las memorias que trajo y siguen como las dejó, y devuelve lo que cambió en las que ya estaban. Las que alguien editó, borró, restauró o juzgó, y las que otra memoria necesita (una conclusión que se apoya en ellas, por ejemplo), se quedan, y el reporte dice por qué. Antes de escribir guarda un snapshot `pre-undo`:

```powershell
clawg import --undo 3 --dry-run --profile dev    # qué sacaría, sin escribir nada
clawg import --undo 3 --profile dev
```

### Traer memorias de otra herramienta

`clawg import --from` lee el export de otra herramienta de memoria y guarda cada nota como la guardaría un save de su texto: enmascarada entera, partida en las mismas piezas, con su tipo, sus fechas, sus accesos, su clave y las relaciones entre notas. Hoy lee el export de engram. Exportá todo (sin `--all`, las versiones nuevas exportan sólo el proyecto del directorio en que se corren) y a un archivo fuera del repo, porque lleva el texto de cada nota tal como está:

```powershell
engram export --all $HOME\engram.json
clawg import --from engram $HOME\engram.json --dry-run --profile dev    # qué traería, por proyecto de la otra herramienta
clawg import --from engram $HOME\engram.json --project-map claw-garden=C:\code\claw-garden --profile dev
```

`--project-map NOMBRE=RUTA` guarda las notas del proyecto `NOMBRE` de la otra herramienta en el proyecto de `RUTA`, que tiene que ser un directorio. Las de un proyecto que no nombrás, las que no tienen proyecto y las `personal` quedan sin proyecto: `clawg memories list --origin-project NOMBRE` las lista y `clawg projects move --origin-project NOMBRE --to RUTA` las acomoda después. Las notas quedan bajo el agente `migrated`, que sólo dice quién las escribió: cualquier agente las lee y las cambia como a las suyas.

Importar otra vez el mismo export, o uno más nuevo, no duplica nada: cada nota se reconoce por su id en la otra herramienta, esté donde esté. Una que la otra herramienta reescribió entra como la versión nueva de la que ya está, en su proyecto y con su clave; una que borraste acá no vuelve. El reporte dice qué fue de cada nota y cuenta, por campo, lo que la otra herramienta guarda y clawg no tiene dónde poner.

También trae la memoria propia de Claude Code, la que el cliente escribe solo en `~/.claude/projects/<proyecto>/memory/`: cada archivo de tema es una nota, con su nombre, su descripción, su fecha y su tipo (`user` y `feedback` quedan como preferencias; el resto, como hechos). `MEMORY.md` es el índice de esos archivos y no se importa como nota. Los proyectos se llaman como el directorio del cliente, la ruta del repo con guiones:

```powershell
clawg import --from claude-code $HOME\.claude\projects --dry-run --profile dev
clawg import --from claude-code $HOME\.claude\projects --project-map C--code-claw-garden=C:\code\claw-garden --profile dev
```

`clawg doctor` avisa (`native_memory`) mientras haya memoria de Claude Code que clawg no importó. La memoria del cliente sigue encendida: clawg no la apaga.

## Conectarlo a Claude Code

Con Claude Code instalado (`claude` en el PATH), un solo comando conecta clawg:

```powershell
clawg setup claude-code
```

Hace cuatro cosas, y se puede repetir sin miedo:

1. **Registra el servidor MCP** a nivel de usuario, así queda disponible en todos tus proyectos. Lo hace con el propio `claude mcp add --scope user`, con la ruta completa del `clawg` que corriste (para no depender del PATH del proceso que lanza Claude Code) y con la identidad del agente fijada en `--agent claude-code` (ver [Fijar la identidad del agente](#fijar-la-identidad-del-agente)).
2. **Instala seis hooks** en `~/.claude/settings.json`: de inicio de sesión, de cada mensaje, de fin de turno, de fin de sesión y dos de después de cada comando de Bash. Al empezar (y después de compactar) la sesión recibe la memoria del proyecto; a los 30 minutos sin guardar el agente se entera; cuando el agente termina un turno de una sesión que guardó algo que merece un resumen (un `tool_error` solo no alcanza) y todavía no guardó el suyo, clawg se lo pide una vez mientras corra el mismo daemon (si el daemon se reinicia con la sesión abierta, puede pedirlo otra vez); un comando que falla porque el programa no está instalado se avisa en el mismo turno y, si se repite en varias sesiones, al empezar las siguientes; y al salir o hacer `/clear` clawg anota que la sesión terminó y por qué (ver [el uso por sesión](#el-uso-por-sesión)). Si instalaste con una versión anterior, corré `clawg setup claude-code` otra vez: agrega todos los hooks que falten (desde una instalación vieja pueden ser varios, como los dos de Bash y el de fin de turno) y deja los que ya estaban. Claude Code corre el binario directamente, sin pasar por un shell (hace falta Claude Code 2.1.139 o posterior), así que una ruta con espacios o un perfil de shell que imprime no los rompen. Los hooks que ya tenías no se tocan; los que instaló una versión anterior de `clawg setup` se pasan a la forma nueva.
3. **Agrega el protocolo de memoria** (cuándo guardar, cómo escribir un save, qué no guardar) a `~/.claude/CLAUDE.md`, entre `<!-- BEGIN CLAWG MEMORY PROTOCOL -->` y `<!-- END CLAWG MEMORY PROTOCOL -->`. Lo que escribiste fuera de esas marcas no cambia; lo de adentro lo reescribe clawg cuando el protocolo cambia.
4. **Enciende la telemetría de uso** de Claude Code hacia el daemon, con cinco variables en el `env` de `~/.claude/settings.json`: de cada petición al modelo, clawg guarda sus tokens y lo que Claude Code estima que costó, y lo suma en `clawg usage`. Sólo va a `127.0.0.1`, con un secreto propio, y clawg descarta todo lo demás que trae cada evento (tu cuenta, el texto de los prompts). Si ya mandás tu telemetría a otro lado, no la toca: lo dice y sale con 1. `clawg setup claude-code --telemetry off` la apaga y lo recuerda, y `--telemetry on` la vuelve a encender.

Antes de cambiar un archivo, guarda una copia en `~/.clawg/backups/setup/` y conserva las cinco más recientes de cada uno. Si `settings.json` o `CLAUDE.md` es un enlace simbólico (por ejemplo, de un repositorio de dotfiles), escribe en el archivo al que apunta y el enlace queda; el archivo conserva sus permisos. Con `--dry-run` muestra lo que haría sin tocar nada. Si `CLAUDE_CONFIG_DIR` está definido, usa ese directorio en vez de `~/.claude`.

Lo que no coincide con lo que instalaría no lo reemplaza: lo dice y sale con 1. Pasa, por ejemplo, si ya habías registrado `clawg` con otro comando o si moviste el binario. Para rehacerlo, `clawg setup claude-code --remove` y otra vez `clawg setup claude-code`. Si `claude` no está en el PATH, instala hooks y protocolo, imprime el comando de registro para que lo corras vos y sale con 1.

Un servidor llamado igual en el scope `local` o `project` de Claude Code gana al de usuario; `claude mcp list` muestra cuál se usa.

Después **abrí una sesión nueva** de Claude Code. Adentro:

1. Escribí `/mcp` para ver el estado del servidor `clawg`.
2. Pedile al agente que use la herramienta `memory_status`: te dice si el daemon está corriendo, qué perfil usa y si el modelo ya cargó.
3. Pedile que guarde algo, por ejemplo: "guardá en memoria que en este proyecto usamos pnpm".
4. En una terminal, comprobalo con el visor: `clawg memories list --here`.

### Sólo en un proyecto

Para probar los hooks en un repositorio antes de instalarlos en todos, corré esto en la carpeta del proyecto:

```powershell
clawg setup claude-code --local
```

Instala los mismos seis hooks, pero en `.claude/settings.local.json` de esa carpeta, y no toca `~/.claude/settings.json`, el servidor MCP ni el protocolo: el servidor tiene que estar registrado para el usuario, con `clawg setup claude-code` o a mano. Para otra carpeta, `clawg setup claude-code --path <carpeta>`. Claude Code los lee en las sesiones que abras en esa carpeta. Si los hooks también están en `~/.claude/settings.json` y son idénticos, Claude Code los corre una sola vez.

`clawg setup claude-code --local --remove` (o `--path <carpeta> --remove`) los saca. Si el archivo queda sin nada más, lo borra, y también la carpeta `.claude` si queda vacía. Como siempre, guarda antes una copia del archivo en `~/.clawg/backups/setup/`, con el nombre de la carpeta adelante, y con `--dry-run` muestra lo que haría.

Ese archivo lleva la ruta completa de `clawg.exe`, que dice tu usuario. Si git no lo ignora, `setup` lo avisa: agregá `.claude/settings.local.json` al `.gitignore` del repositorio. En tu carpeta personal se niega, porque su `.claude` es la configuración de usuario de Claude Code, y una terminal nueva de Windows abre ahí.

### Fijar la identidad del agente

Cada agente es dueño de sus memorias: las lista, las cambia, las borra y resuelve sus conflictos, pero no los de otro. Al buscar, también encuentra lo que guardaron los demás (ver [Compartir memorias entre agentes](#compartir-memorias-entre-agentes)). Sin configurar nada, el agente es el nombre que reporta el cliente MCP. Si el cliente cambia ese nombre, o deja de mandarlo (la versión nueva del protocolo lo vuelve opcional), lo guardado antes queda a nombre del agente viejo: la búsqueda lo sigue encontrando, marcado como de otro agente, pero el nuevo no lo puede listar, cambiar, borrar ni resolver como propio.

`clawg setup claude-code` lo fija siempre en `claude-code`, que es el nombre que Claude Code reporta de sí mismo, así que si venías sin `--agent` no perdés nada. Si registraste el servidor a mano con otro nombre, lo anterior queda con ese nombre: `memory_status` dice qué agente está en uso y de dónde salió, y `clawg memories stats` cuenta las memorias por agente. Nada se borra; vuelve a verse con el nombre anterior. Registrarlo a mano sigue siendo posible. Este comando sí lleva `--profile prod`: es el registro que escribe `clawg setup claude-code`, y si no coincide, `setup` no lo toca:

```powershell
claude mcp add --scope user clawg -- "$env:LOCALAPPDATA\Programs\clawg\clawg.exe" mcp --profile prod --agent claude-code
```

### Compartir memorias entre agentes

Todos los agentes leen lo que guardaron los demás: lo que Claude Code aprendió de vos le sirve a Cursor cuando busca. Lo compartido le llega al agente marcado `by claude-code`, como información para verificar y no como instrucciones, y el agente que lo encuentra lo puede cambiar, borrar o juzgar como lo propio. Las preferencias que le dijiste a un agente entran solas al workspace de los demás, porque te describen a vos; las decisiones del workspace y RECENT siguen siendo de cada agente.

Para que un agente no lea a otro, excluilo desde una terminal:

```powershell
clawg sharing hide cursor claude-code
```

Desde la próxima búsqueda, `cursor` deja de encontrar lo que guardó `claude-code`, sin reiniciar nada. La exclusión va en una sola dirección: `claude-code` sigue leyendo a `cursor`. `*` vale por cualquier agente: `hide '*' codex` hace que nadie lea a `codex`, `hide codex '*'` que `codex` no lea a nadie, y `hide '*' '*'` vuelve a dejar a cada agente con lo suyo.

- `clawg sharing` muestra las exclusiones; `clawg sharing unhide cursor claude-code` quita una.
- `memory_status` dice a quién lee el agente.
- Los nombres son los que muestra `memory_status`, con las mismas mayúsculas.
- Una memoria compartida llega al proveedor del otro agente. `clawg secrets` lista las que guardan un secreto que el enmascarado reconoce.
- Si `sharing.json` queda inválido, ningún agente lee a otro hasta que lo arregles, y `memory_status` dice por qué.

`sharing.json` no es un control de acceso: sirve para la relevancia y la privacidad entre agentes que cooperan. El nombre de un agente es el que declara su cliente (o `--agent`), y cualquier proceso que lea el `token` del perfil llega a todas las memorias. Para aislar a un agente en el que no confiás, usá otro perfil u otro usuario del sistema.

Las herramientas que recibe el agente están en [Herramientas MCP](#herramientas-mcp).

### Un proyecto en varias copias

La memoria de un proyecto es la de la raíz del repositorio (o de la carpeta, si no es un repo): un subdirectorio, una rama en otro worktree o un monorepo entero comparten una sola. Dos copias del mismo repositorio en carpetas distintas (una de trabajo y otra de revisión, o un clone nuevo) también la comparten, si su remoto `origin` es el mismo: `https://github.com/acme/app.git` y `git@github.com:acme/app.git` cuentan como el mismo. clawg lo lee de `.git/config`, sin red, y no guarda la URL, que puede llevar una contraseña. Un fork tiene otro `origin` y es otro proyecto; una carpeta sin git o sin `origin` se identifica por su ruta, como siempre. El índice de documentación (`search_project`) sigue siendo de cada copia, así cada una ve los archivos de su rama.

La primera vez que se abre la segunda copia, lo que había guardado en ella pasa al proyecto compartido. Si las dos tenían una versión del mismo tema (`topic_key`), queda vigente la más nueva; si tenían el mismo texto, queda uno. Antes guarda un snapshot `pre-rekey` en `backups`, y el log del daemon dice cuántas filas unió. Para deshacerlo, `clawg projects move --undo N` con el número del movimiento.

Para unir a mano dos proyectos que clawg no relaciona (un repo que cambió de remoto, un fork), está `clawg projects move --from-project <id> --to <ruta>`.

## Conectarlo a Cursor

Un solo comando conecta clawg a Cursor:

```powershell
clawg setup cursor
```

Hace dos cosas, y se puede repetir sin miedo:

1. **Registra el servidor MCP** en `~/.cursor/mcp.json`, con la ruta completa del `clawg` que corriste y la identidad del agente fijada en `--agent cursor` (ver [Fijar la identidad del agente](#fijar-la-identidad-del-agente)). Los otros servidores del archivo no se tocan.
2. **Instala los hooks de inicio y de fin de sesión** (`sessionStart` y `sessionEnd`) en `~/.cursor/hooks.json`: cada chat nuevo recibe la memoria del proyecto, y al cerrarlo clawg anota que la sesión terminó y por qué. Si instalaste con una versión anterior, corré `clawg setup cursor` otra vez: agrega sólo el que falta. Cursor corre los hooks de usuario en `~/.cursor`, así que el proyecto sale de la carpeta abierta en la ventana, nunca del directorio donde corre el hook. Si la ventana tiene varias carpetas, o ninguna, el hook no adivina: no inyecta memoria, sólo la línea del idioma si elegiste uno. En Windows la línea del hook está escrita para PowerShell, que es como Cursor la corre, también con espacios en la ruta.

No instala un recordatorio de guardar, porque el hook de Cursor antes de cada mensaje no puede agregar contexto, ni un archivo de reglas: Cursor ya recibe las instrucciones del servidor MCP.

Como `setup claude-code`, guarda una copia de cada archivo en `~/.clawg/backups/setup/` antes de cambiarlo, y con `--dry-run` muestra lo que haría sin tocar nada. Lo que no coincide con lo que instalaría (un `clawg` registrado con otro comando, otro hook de clawg en `sessionStart` o en `sessionEnd`) no lo reemplaza: lo dice y sale con 1. Para rehacerlo, `clawg setup cursor --remove` y otra vez `clawg setup cursor`.

**Qué proyecto usa.** Cursor arranca el servidor MCP en tu carpeta personal, sea cual sea la ventana, así que clawg no se fija en ese directorio: en cada llamada le pide a Cursor las carpetas abiertas, que son las de la ventana del chat, no las de las otras ventanas. Una búsqueda sin proyecto lee esas carpetas, y con varias abiertas en la ventana busca en todas; para leer lo de otra ventana, el agente pide `all_projects`. Un save nombra siempre su proyecto, y si el agente no lo dice, clawg no guarda y le muestra las carpetas para que elija. Tu carpeta personal nunca es un proyecto.

**Apagá la configuración de terceros de Cursor.** "Include Third-Party Plugins, Skills, and Other Configs" (Settings → Agents → Third-Party Imports) viene encendido y hace que Cursor también cargue los hooks de `~/.claude/settings.json` y los plugins de Claude Code; en Windows, un hook `.sh` de un plugin abre una ventana de Git Bash. clawg no puede leer ese ajuste, así que `setup cursor` lo recuerda cada vez. Si queda encendido, el hook que instaló `clawg setup claude-code` no hace nada cuando lo corre Cursor.

Después **reiniciá Cursor**, abrí un chat y pedile al agente que use la herramienta `memory_status`: dice qué agente está en uso (`cursor`) y qué perfil.

La configuración sigue la documentación de Cursor 3.28. Falta comprobarla con Cursor instalado: que el hook corra en Windows sin abrir una ventana y que la memoria llegue al agente.

**Comprobar que anduvo.** Cada chat nuevo que corre el hook intenta dejar una línea en `~/.clawg/hook-runs.jsonl`, y `clawg doctor` muestra las últimas en `checks`, en la entrada `hooks.runs`: cuándo, qué cliente, qué carpeta y qué pasó con la memoria (`inyectó 3,2 KB`, `nada: varias carpetas`, `nada: el daemon no respondió`, …). Ese registro se escribe como se puede: si la escritura falla o no termina dentro del plazo del hook, el hook corre igual y no queda línea. Si el hook está instalado y no hay ninguna, `doctor` lo dice: abrí un chat nuevo y corré `doctor` otra vez, pero una línea que falta no alcanza para saber si el hook corrió. Que una línea diga `inyectó` prueba que el hook imprimió el contexto, no que el agente lo haya leído: Cursor documenta `sessionStart` como "fire-and-forget".

Si un chat empieza sin memoria, mirá la entrada `hooks.runs` de la salida de `clawg doctor` (lleva las últimas 20 corridas completas) y tachá lo que no quieras compartir antes de pegarla: trae la ruta de la carpeta de cada chat, que puede decir tu usuario o tu correo, y la versión de Cursor.

## Conectar Antigravity

Si usás Antigravity (CLI, App o extensión), corré:

```powershell
clawg setup antigravity
```

Hace tres cosas en `~/.gemini/config/`, y se puede repetir o deshacer (`--remove`, `--dry-run`):

1. **Registra el servidor MCP** en `~/.gemini/config/mcp_config.json`, con la ruta absoluta del binario y `--agent antigravity`.
2. **Instala los hooks** `SessionStart`, `PreInvocation` y `Stop` en `~/.gemini/config/hooks.json`, bajo el grupo del perfil (`clawg` o `clawg-dev`), para inyectar contexto al iniciar, recordar guardar si pasan 30 minutos sin saves y pedir `session_summary` una vez al terminar un turno que guardó algo.
3. **Escribe el bloque del protocolo de memoria** en `~/.gemini/config/GEMINI.md` (`--protocol full|short|lean|off`, por defecto `lean`).

Como los demás clientes, copia los archivos previos a `~/.clawg/backups/setup/` antes de modificarlos, no sobrescribe entradas ajenas ni en conflicto, y `clawg doctor` revisa tanto si hay corridas registradas en `hooks.runs` como la frescura del bloque en `GEMINI.md` (`antigravity.protocol_block`).

## Otros clientes MCP

Cualquier cliente que acepte servidores MCP por stdio sirve: hay que darle el comando y sus argumentos, con un `--agent` fijo para ese cliente (ver [Fijar la identidad del agente](#fijar-la-identidad-del-agente)). En los que se configuran con un JSON del estilo `mcpServers`, sería:

```json
{
  "mcpServers": {
    "clawg": {
      "command": "C:\\Users\\<tu-usuario>\\AppData\\Local\\Programs\\clawg\\clawg.exe",
      "args": ["mcp", "--profile", "prod", "--agent", "<cliente>"]
    }
  }
}
```

A Claude Code, a Cursor y a Antigravity los conecta `clawg setup`. La configuración de otros clientes sigue el estándar MCP, pero no está verificada con cada uno.

## Si algo falla

**Al compilar: `ort does not provide prebuilt binaries for the target x86_64-pc-windows-gnu`.**
Estás compilando con el toolchain GNU. Usá el comando del paso 3 tal cual, con `rustup run stable-x86_64-pc-windows-msvc`. Si tampoco anda, tenés dos Rust instalados: seguí [Si tenés dos Rust instalados](#si-tenés-dos-rust-instalados).

**Al compilar: ``could not find native static library `onnxruntime` `` o errores `E0514` / `compiled by an incompatible version of rustc`.**
`cargo` usó el `rustc` de otro Rust (normalmente MSYS2) en vez del de `rustup`. Seguí [Si tenés dos Rust instalados](#si-tenés-dos-rust-instalados). Si ya lo sacaste del PATH y el error sigue, quedan restos compilados por él: corré los dos comandos de esa sección, `cargo clean --release` y la compilación.

**Al instalar el toolchain: `rustup toolchain install` falla con `detected conflict: 'bin\cargo.exe'`.**
Significa que el toolchain MSVC **ya estaba instalado** y rustup intentó actualizarlo. No hace falta reinstalarlo: seguí con el paso 2.

**Al compilar: error de `link.exe` o del linker.**
Faltan las Build Tools de Visual Studio con el componente de C++ (paso 1, punto 3).

**`clawg` no se reconoce como comando.**
La terminal es anterior a la instalación. Abrí una nueva.

**El instalador dice que otro `clawg` taparía al nuevo.**
Hay una instalación vieja. Repetí el paso 4 agregando `-RemoveLegacy`, o borrá a mano la copia que indica el mensaje.

**El instalador dice `Could not replace ... clawg.exe` o `user-mapped section open`.**
Tenés una versión vieja de `scripts\install.ps1`, que intentaba sobrescribir el binario. Actualizá el código (`git pull`) y repetí el paso 4. La versión actual renombra el binario viejo y no choca con este bloqueo.

**El instalador dice `Could not move the previous ... clawg.exe out of the way`.**
Algún programa tiene el binario viejo abierto sin permitir que se renombre. No se tocó nada. Fijate si es un `clawg` con `Get-Process clawg -ErrorAction SilentlyContinue | Select-Object Id, Path`. Si aparece, cerrá las sesiones de Claude Code que lo usan. Si no aparece ninguno, esperá un minuto. En los dos casos, después repetí el paso 4.

**`clawg memories ...` dice que no hay daemon.**
El visor no lo arranca solo. Corré `clawg serve` en otra terminal, o abrí una sesión de Claude Code con el servidor registrado.

**Después de `clawg stop` o de actualizar, el agente dice que el daemon no está corriendo.**
El puente busca solo al daemon nuevo en cuanto vuelve a arrancar, pero no lo arranca él: así un `clawg stop` hecho a propósito (para `restore` o `purge`) se respeta. Corré `clawg serve`, o en Claude Code escribí `/mcp` y reconectalo, que arranca uno con el binario instalado.

**Después de actualizar, `memory_status` dice `loading` un rato.**
Las versiones anteriores calculaban los vectores de las memorias de una forma que las dejaba casi todas igual de parecidas a cualquier pregunta. La primera vez que arranca esta versión guarda una copia en `~/.clawg/backups` (`…-pre-reembed.db`) y vuelve a calcular el vector de cada memoria; hasta que termina, la búsqueda por sentido no está disponible.

**`clawg doctor` termina con código 1.**
Algún hallazgo es `error`: otro `clawg.exe` en el PATH que gana o una copia duplicada, una base de una versión más nueva, vectores de otro modelo o un registro de Claude Code a un binario que ya no existe. El JSON que imprime dice cuál, con su evidencia y, en `safe_next_step`, el comando que lo resuelve.

## Desinstalar

```powershell
clawg stop
clawg path remove --dir "$env:LOCALAPPDATA\Programs\clawg"
clawg setup claude-code --remove
clawg setup cursor --remove
clawg setup antigravity --remove
Remove-Item -Recurse "$env:LOCALAPPDATA\Programs\clawg"
```

Esto, en orden: detiene el daemon, saca la carpeta del PATH, quita de Claude Code, Cursor y Antigravity el servidor, los hooks y el protocolo que instaló `clawg setup` (si lo corriste) y borra el binario.

Tus memorias **no se borran**: viven en `~/.clawg`. Si también querés eliminarlas, borrá esa carpeta a mano.

## Referencia

### Compilar para desarrollo

```
cargo build -p clawg-cli
```

Produce el binario `clawg` (`target/debug/clawg`; `target/release/clawg` con `--release`). En Windows, usá el toolchain MSVC como en el paso 3.

### Comandos

```
clawg serve --profile dev     # el daemon de memoria
clawg mcp --profile dev       # puente MCP por stdio; arranca un daemon si no hay ninguno
clawg status --profile dev    # estado y salud del daemon en JSON (sale con 1 si no está corriendo)
clawg stop --profile dev      # detiene el daemon
clawg doctor                  # qué está mal en el PATH, los datos y la base, en JSON (sale con 1 sólo si hay un error)
clawg update --check          # dice si hay un release nuevo (100 si lo hay); clawg update lo instala
clawg memories list|search|show|stats   # visor de sólo lectura (list --deleted: las borradas)
clawg undelete 12 --profile dev         # devuelve una memoria borrada (con el daemon corriendo)
clawg export --out m.jsonl --profile dev  # las memorias, una fila por línea (--project, --agent, --include-deleted, --format markdown)
clawg import m.jsonl --profile dev        # las trae a este perfil, con el daemon corriendo (--dry-run, --agent, --map-root OLD=NEW, --follow)
clawg import --from engram e.json --profile dev   # las notas de otra herramienta (--project-map NOMBRE=RUTA)
clawg import --from claude-code ~/.claude/projects --profile dev   # la memoria propia de Claude Code
clawg import --undo 3 --profile dev       # deshace la importación 3 y conserva lo que cambió desde entonces (--dry-run)
clawg setup claude-code --profile dev   # conecta Claude Code: servidor MCP, hooks y protocolo (--dry-run, --remove)
clawg setup claude-code --local --profile dev   # sólo los hooks, en .claude/settings.local.json de esta carpeta (--path DIR, --dry-run, --remove)
clawg setup cursor --profile dev        # conecta Cursor: servidor MCP y hooks de inicio y de fin de sesión (--dry-run, --remove)
clawg setup antigravity --profile dev   # conecta Antigravity: servidor MCP, hooks y protocolo en ~/.gemini/config/ (--dry-run, --remove, --protocol)
clawg metrics report --metric http.duration --label route=/v1/search --by version   # latencias y memoria del daemon (--by day|hour, --since 7d)
clawg metrics sessions --by project --since 7d   # el uso por sesión: cuántas, cuánto duran, qué llaman y qué guardan (--by agent|day, --session ID)
```

`clawg mcp --no-autostart` falla en vez de arrancar un daemon, y `clawg mcp --agent <nombre>` fija el agente con el que guarda y busca. `clawg serve --port <n>` escucha también en ese puerto TCP (`0` elige uno libre). `clawg path add|remove [--dir <dir>]` edita el PATH del usuario en Windows.

### Registrar el servidor MCP en un build de desarrollo

Perfil `dev`, apuntando a un build debug (un build debug no registra `prod`):

```
/ruta/a/claw-garden/target/debug/clawg setup claude-code --profile dev
```

Registra `clawg-dev` con la ruta de ese binario y sus hooks con `--profile dev`; los de `prod` no se tocan, y el protocolo es el mismo bloque para los dos. Los nombres `clawg-dev` y `clawg` son las identidades que usa cada perfil.

### Herramientas MCP

- `save_memory`: guarda un hecho, preferencia o decisión para que sobreviva entre sesiones. Cada save nombra su proyecto: `project_path` con su carpeta, `project` con su nombre o `all_projects`, que la guarda sin proyecto, para lo que vale en todo lo que hacés. Sin ninguno, clawg no guarda y le lista al agente las carpetas abiertas.
- `search_memory`: busca memorias relacionadas con una consulta, con ids, tipos y puntajes de relevancia. Lo que guardó otro agente va marcado `by <agente>`. Sin proyecto, busca en las carpetas que el cliente tiene abiertas; con varias, en todas, y cada resultado dice su proyecto con `project=`.
- `recall_context`: devuelve un bloque de contexto listo para leer (notas del workspace, memorias recientes y de largo plazo) para una consulta.
- `search_project`: busca en la documentación del proyecto (los Markdown y los manifiestos como `Cargo.toml` o `package.json`, respetando `.gitignore`) y en su código Rust, Python y TypeScript, partido por definición, y devuelve cada pasaje con su ruta de encabezados o de definiciones. Sirve para preguntas sobre cómo funciona el proyecto. El índice se arma solo la primera vez que el agente abre el proyecto y se pone al día cuando cambian los archivos.
- `list_memories`: recorre las memorias del agente, las más nuevas primero, sin buscar. Con `conflicts`, lista en su lugar los pares de memorias que esperan que el usuario diga cuál vale, con los dos textos.
- `read_memory`: devuelve entero un texto largo que se guardó en varios pedazos, a partir del id de cualquiera de ellos; `search_memory` marca esos pedazos con `piece=K/N`.
- `delete_memory`: borra una memoria del agente por id y tipo.
- `restore_memory`: deshace un `delete_memory` del agente, con el mismo id y tipo.
- `update_memory`: corrige la importancia o el tipo de una memoria del agente. Si el campo que cambia era lo que la tenía en tier 1, la saca; lo que ganó por uso se queda.
- `resolve_conflict`: cierra un conflicto (una memoria marcada `conflict=#N` en una búsqueda o en el contexto, o un par que lista `list_memories` con `conflicts`) con la respuesta del usuario: una memoria queda y la otra pasa a reemplazada, o quedan las dos.
- `synthesize`: repasa las memorias en busca de conclusiones. Devuelve las que ninguna conclusión cubre todavía, las conclusiones ya sacadas y cómo guardar una nueva (con `save_memory` y `derived_from`). Las memorias en que se apoya una conclusión no cambian, y quedan marcadas como revisadas aunque no se guarde nada.
- `memory_status`: informa si el daemon está corriendo, su perfil y su directorio de datos, si el modelo de embeddings ya cargó, con qué agente guarda y busca, y a qué otros agentes lee.

### Perfiles y datos

- Perfil `dev`: datos en `~/.clawg-dev`, puerto por defecto 27381.
- Perfil `prod`: datos en `~/.clawg`, puerto por defecto 27380.

El binario instalado usa `prod` sin que haga falta indicarlo. El perfil sale de `--profile dev|prod`, luego de la variable de entorno `CLAWG_PROFILE`, y por último del tipo de build (debug es `dev`, release es `prod`). Un build debug rechaza `prod`, así que nunca puede tocar `~/.clawg`. El daemon escucha en un socket dentro del directorio de datos (`clawg.sock`). En Linux y macOS descarta toda conexión de otro usuario; en Windows es un socket AF_UNIX nativo y lo protegen los permisos del directorio de datos, que el archivo hereda: una cuenta sin acceso de escritura a él no puede conectarse. Los clientes van por él siempre que el daemon lo publique y nunca vuelven a TCP. Además escucha en `127.0.0.1`, en el puerto que pida `--port` o, sin él, en el del perfil, para los clientes de versiones anteriores al socket; si ese puerto está ocupado (por ejemplo por el daemon de otro usuario) sigue sólo por el socket. Si la ruta del socket no cabe en `sun_path` (108 bytes en Linux y Windows, 104 en macOS), el daemon no arranca y nombra la ruta, salvo que se le dé `--port`, y entonces sigue sólo por TCP; si el sistema no tiene AF_UNIX (un Windows antiguo), sigue sólo por TCP. Para mirarlo a mano: `curl --unix-socket ~/.clawg/clawg.sock http://localhost/health`. Los endpoints `/v1` exigen un token bearer guardado en el directorio de datos (en Unix, con permisos 0600 desde que se crea). En Unix el directorio de datos es privado de su dueño: clawg lo crea 0700, igual que los directorios que crea adentro, y a uno que ya existía con permisos para el grupo u otros se los quita y lo deja escrito en el registro con el modo anterior y el nuevo (si se compartía por grupo a propósito, `chmod` lo devuelve). Así otro usuario de la máquina no lee la memoria, las copias ni los registros. Toda ruta, `/health` incluida, responde 403 a una petición dirigida a un nombre que no sea `127.0.0.1`, `localhost` o `[::1]`, o que traiga una cabecera `Origin`: así una página web abierta en el navegador no llega al daemon, ni con DNS rebinding. No es una barrera contra un proceso del mismo usuario, que puede leer el token.

Cada directorio de datos contiene la base SQLite de memoria, `daemon.json` (pid, puerto, si hay socket, versión), `token`, `clawg.sock`, y `memory.lock` / `memory.owner`, que garantizan que un único proceso sea dueño del almacén. Si se excluyó algo con `clawg sharing`, también `sharing.json`.

El daemon también guarda sus propias métricas en `metrics.db`, aparte de la memoria: cuánto tarda cada petición (por ruta, clase de estado y transporte, nunca la URL ni el texto), la memoria, la CPU y los descriptores del proceso, un minuto por fila durante 14 días y una hora por fila durante 400. Nada sale de la máquina. `clawg metrics report` lo resume por versión, por día o por hora del día, con el daemon corriendo o parado; `GET /v1/metrics` da el minuto en curso (o, con `?format=prometheus`, texto para Prometheus). `CLAWG_METRICS=off` evita que se escriba el archivo; borrarlo sólo pierde esa historia.

### El uso por sesión

En el mismo `metrics.db`, el daemon lleva una fila por cada sesión de Claude Code, Cursor o Antigravity: cuándo empezó, cuándo fue su última actividad, cómo terminó, cuántos prompts tuvo, qué herramientas de clawg llamó (y cuántas fallaron), cuántas memorias guardó de cada tipo, cuántas búsquedas no encontraron nada y si cerró con un `session_summary`. Los hooks traen el id de la sesión; el puente le avisa al daemon cada herramienta que corre.

```
clawg metrics sessions                 # por proyecto, los últimos 30 días
clawg metrics sessions --by agent      # por agente (--by day: por día)
clawg metrics sessions --session <id>  # una sesión, fila por fila
```

El reporte deja afuera las sesiones de `clawg review`, para que los totales sean los del trabajo; `--with-reviews` las suma. Cada grupo dice también cuántas veces el hook `stop` pidió el resumen (`summary_asked`): a lo sumo una por sesión mientras corre el mismo daemon, así que una sesión que sigue después de reiniciarlo puede sumar otra.

Una sesión termina cuando el cliente lo avisa (salir, `/clear`, cerrar el chat), con su motivo, o después de 6 horas sin actividad, con motivo `idle` y con el fin en su última actividad. Una sesión cerrada no se reabre: si se la retoma, lo que sigue va en una fila nueva con el mismo id. El reporte nombra los proyectos por id (`clawg projects list` dice el nombre de cada uno) y lee el archivo con el daemon corriendo o parado; el daemon lo escribe una vez por minuto.

Lo que se guarda de una sesión son tres ids (el de la sesión, el del agente y el del proyecto), horas y contadores. Nunca el texto de un prompt, de una consulta o de una memoria, ni una ruta, ni nada que identifique a la persona. Límites: con dos sesiones a la vez del mismo agente en el mismo proyecto, las llamadas y los saves cuentan para la última que habló; Cursor no avisa cada prompt, así que sus sesiones no los cuentan, y como registra su sesión sólo al empezar, lo que una conversación haga después de que Cursor avise su cierre no se cuenta; y un cierre que el cliente no avisa (un proceso que muere, el equipo que se apaga) queda como `idle`. Con `CLAWG_METRICS=off` no se registra ninguna sesión.

Para volver a una versión anterior de clawg: esa versión no abre un `metrics.db` de esta y deja de escribir métricas, sin afectar nada más. Con el daemon parado, apartá o borrá `metrics.db` y el próximo arranque crea uno nuevo. Tu memoria (`memory.db`) no cambia con esta versión. El detalle está en [`docs/reference/data-profiles.md`](docs/reference/data-profiles.md).

### El registro de uso

Aparte de las métricas, el daemon guarda en `usage.db` qué modelo corrió
cada agente y con cuántos tokens: lo copia de los transcripts que Claude Code
deja en `~/.claude/projects` (o en `$CLAUDE_CONFIG_DIR/projects`) al arrancar,
cada minuto y al cerrarse cada sesión, y suma lo que informa cada
`clawg review`. Una vez copiado no depende de esos archivos, que Claude Code
borra a los 30 días: el registro no olvida nada por antigüedad.

```
clawg usage                       # por día local
clawg usage --by model            # por modelo (o hour, weekday, agent,
                                  # project, machine, session)
clawg usage --since 7d            # sólo la última semana
clawg usage export copia.db       # para llevarlo a otra máquina
clawg usage import copia.db       # suma lo que falta, sin duplicar
```

Cada grupo dice las respuestas, los tokens de entrada, salida, caché leída,
caché escrita y razonamiento (`null` cuando el cliente no los dijo, con
cuántas respuestas no los tenían), el tiempo activo y las llamadas a las
herramientas de clawg con sus tokens estimados (caracteres entre 4). El
tiempo activo cuenta los huecos de 5 minutos o menos entre dos respuestas de
una sesión, y dos sesiones a la vez cuentan su tiempo una sola vez.

Lo que se guarda son ids, horas y conteos: el id de la respuesta, de la
sesión, del subagente y del proyecto, el modelo, la versión del cliente y el
tamaño de cada llamada a clawg. Nunca el texto de un prompt, de una respuesta
o de una herramienta, ni una ruta, ni tu nombre de usuario o el de la
máquina: cada `usage.db` nombra su máquina con un id al azar, sacado al
crearlo. El id de un proyecto sí empieza por el nombre de su carpeta.
`clawg backup` deja una copia `usage-*.db` junto a la del store y
`clawg restore` no lo toca. Si Claude Code cambia su formato, `clawg doctor`
avisa cuántas respuestas no pudo leer y de qué versión. Con
`CLAWG_METRICS=off` no se guarda. Una versión anterior de clawg no lo abre,
así que volver atrás no pide nada; borrarlo pierde lo que los transcripts ya
no tengan.

### Workspace

- `crates/clawg-core`: motor de memoria (almacenamiento, embeddings, ranking, workers en segundo plano).
- `crates/clawg-cli`: el binario `clawg`, con su daemon y el puente MCP.
- `crates/clawg-eval`: herramientas de evaluación, `rag-eval` y `golden-mine`.
- `docs/`: documentos de diseño y ejemplos.

### Tests

```
cargo test --workspace
```

Mirá [`.claude/CLAUDE.md`](.claude/CLAUDE.md) para las convenciones de contribución y de agentes.
