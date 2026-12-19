# macos-support — Plan

Corre en: local (el código y los tests en Windows), con el CI de GitHub Actions como única máquina macOS · Necesita a la persona: para aprobar este plan, para autorizar el push de la rama y el pull request a `develop` (sin ellos no corre nada en macOS), y para sumar `test (macos-latest)` a los checks requeridos de la rama

## Problema

clawg no tiene ninguna prueba en macOS, y quien usa una Mac no tiene binario ni `clawg update`:

- El CI corre la suite sólo en `ubuntu-latest` y `windows-latest` (`.github/workflows/ci.yml:42`), y `cache.yml:37` escribe la caché sólo para esos dos. `tests/conventions.rs:1478` fija esa línea literal.
- `release.yml:69-78` construye sólo `x86_64-pc-windows-msvc` y `x86_64-unknown-linux-gnu`, y `publish` firma y sube sólo esos dos binarios (`release.yml:194`, `:216-221`, `:234-242`). `conventions.rs:1296-1302` y `:1364-1370` fijan esas listas, y `openspec/specs/release/spec.md:78` (R5) también.
- `clawg update` rechaza un binario de Mac: `PUBLISHED_TARGETS` (`crates/clawg-cli/src/update/eligibility.rs:8`) sólo nombra los dos targets anteriores, y `decide` devuelve `NoReleaseForTarget` para cualquier otro (`eligibility.rs:44-47`). El test `every_refusal_has_its_own_reason` usa justamente `aarch64-apple-darwin` como ejemplo de target sin release (`eligibility.rs:92`).
- En macOS el daemon no mide su memoria: `os_sample` devuelve `ProcessSample::default()` fuera de Linux y Windows (`crates/clawg-cli/src/daemon/process.rs:130-133`). En `clawg metrics` no aparecen `process.rss_bytes`, `process.rss_peak_bytes`, `process.private_bytes`, `process.private_peak_bytes`, `process.threads` ni `process.open_files`, y la sonda del pico de `IdleEmbedder` no tiene qué leer (`openspec/specs/storage/spec.md:810`). La spec lo registra como hueco (`openspec/specs/metrics/spec.md:90-95`, `:440`). Los tests lo esquivan: `the_sample_of_this_process_has_its_memory` sólo corre en Linux y Windows (`process.rs:229`), y `a_daemon_records_its_requests_and_report_reads_them_after_stop` acepta cualquier valor fuera de esos dos (`crates/clawg-cli/tests/binary.rs:725`).
- El README dice que en macOS «esa ruta no está probada» (`README.md:223`). Sus pasos de Linux usan `sha256sum --check --ignore-missing` (`README.md:47`), que macOS no trae.

Lo que ya está listo, verificado leyendo el código:

- Ninguna llamada exclusiva de Linux llega a macOS: `/proc` está detrás de `cfg(target_os = "linux")` (`process.rs:95`), y `malloc_trim` y `mallopt` detrás de `all(target_os = "linux", target_env = "gnu")` (`crates/clawg-core/src/memory/embedding/embedder.rs:736-771`).
- El socket usa el tope de 104 bytes de `sun_path` (`crates/clawg-cli/src/daemon/socket/mod.rs:24-27`), y la credencial del par sale de `peer_cred` de tokio (`socket/unix.rs:45`), que soporta macOS.
- `setup` escribe archivos del home que son iguales en macOS: Claude Code (`setup.rs:924-937`), Cursor (`setup/cursor.rs:335-337`) y Antigravity (`setup/antigravity.rs:393-395`). El único directorio que se calcula es `dirs::home_dir()` (`crates/clawg-core/src/paths.rs:184`).
- `asset_name` arma `clawg-<triple>` y sólo le suma `.exe` en Windows (`crates/clawg-cli/src/update/release.rs:45-48`). En Unix, `update` reemplaza el binario por rename, no lo sobrescribe (`update/effects.rs:419-430`).
- `ort-sys` 2.0.0-rc.12 publica ONNX Runtime para `aarch64-apple-darwin` (`build/download/dist.txt:15` del crate), pero no para `x86_64-apple-darwin`.

## Objetivo y fuera de alcance

**Objetivo.** Que una Mac con chip Apple sea una plataforma de primera clase: la suite pasa en macOS en cada pull request, cada release publica `clawg-aarch64-apple-darwin`, `clawg update` lo reconoce, el daemon mide su memoria como en Linux y Windows, y el README explica cómo instalarlo. Sirve al objetivo 4 del producto (que clawg lo comparta quien trabaje en otra máquina): hoy la memoria no se puede usar desde una Mac sin compilar a mano.

**Fuera de alcance:**

- **Mac Intel (`x86_64-apple-darwin`).** `ort-sys` no publica ONNX Runtime para ese target, y compilarlo aparte es otro cambio.
- **Un script de instalación de shell** (`install.sh`), para Mac o Linux. La instalación en Mac queda como pasos a mano en el README, igual que en Linux.
- **Firma de Apple y notarización.** `clawg update` y `curl` no marcan el archivo con cuarentena. Una descarga desde el navegador sí, y el README dice cómo quitarla.
- **Liberar la memoria del allocator en macOS** (el equivalente de `malloc_trim`, `embedder.rs:747`). Sin una medición en una Mac, no se sabe si hace falta.
- **Comparar las rutas del PATH sin distinguir mayúsculas en `doctor`** (`crates/clawg-cli/src/doctor/mod.rs:99-106`). En APFS sí sería correcto, pero no bloquea a nadie.
- **`clawg path` fuera de Windows.** Sigue devolviendo el error que manda a editar el perfil del shell (`crates/clawg-cli/src/user_path.rs:58-65`).

## Hecho

- **H1.** Dado un pull request, cuando corre CI, entonces la suite y los dos clippy MUST correr también en `macos-latest`, con la misma línea `os:` en `ci.yml` y en `cache.yml`. Lo prueban `conventions.rs::the_ci_workflow_ignores_only_non_code_paths_and_runs_on_every_platform` (hoy `..._runs_on_both_platforms`) y la comparación de `cache.yml` con `ci.yml` (`conventions.rs:1738-1750`).
- **H2.** Dado el daemon corriendo en macOS, cuando se toma una muestra del proceso, entonces `rss_bytes`, `rss_peak_bytes`, `private_bytes`, `private_peak_bytes`, `threads` y `open_files` MUST traer un valor mayor que 0, con el pico mayor o igual al valor actual. Lo prueba `process.rs::tests::the_sample_of_this_process_has_its_memory`, que gana una rama de macOS.
- **H3.** Dado un daemon detenido en macOS, cuando se lee `clawg metrics report --metric process.rss_bytes`, entonces el máximo MUST ser mayor que 0. Lo prueba `binary.rs::a_daemon_records_its_requests_and_report_reads_them_after_stop`, sin la excepción de `binary.rs:725`.
- **H4.** Dado un binario marcado para `aarch64-apple-darwin`, fuera de un `target` de cargo y en `prod`, cuando `clawg update` decide si puede actualizarse, entonces MUST aceptarlo. `x86_64-apple-darwin` MUST seguir rechazado con `NoReleaseForTarget`. Lo prueban `eligibility.rs::tests::a_marked_release_outside_a_cargo_target_on_prod_passes` y `every_refusal_has_its_own_reason`.
- **H5.** Dado `release.yml`, cuando se lee su matriz, entonces sus targets MUST ser exactamente los de `PUBLISHED_TARGETS`. Lo prueba un test de convención nuevo, `conventions.rs::the_published_targets_are_the_ones_the_release_builds`.
- **H6.** Dado `release.yml`, entonces MUST construir `aarch64-apple-darwin` en un runner de macOS fijado, nunca `-latest`. `publish` MUST sumar `clawg-aarch64-apple-darwin` a `SHA256SUMS`, a la atestación y al release. Un paso propio MUST fallar si `otool -L` muestra una biblioteca fuera de `/usr/lib/` y `/System/Library/`. Lo prueban `conventions.rs::the_release_workflow_builds_only_the_cli_with_the_dist_mark` y `the_release_workflow_publishes_last`, ampliados.
- **H7.** Dado el README, entonces MUST nombrar el asset de macOS, el comando que quita la cuarentena (`com.apple.quarantine`) y la versión mínima de macOS. Lo prueba `conventions.rs::the_readme_documents_the_install_and_update_path`, ampliado.
- Nada cambia fuera de: `crates/clawg-cli/src/daemon/process.rs`, `crates/clawg-cli/src/update/eligibility.rs`, `crates/clawg-cli/tests/{binary,conventions}.rs`, `.github/workflows/{ci,cache,release}.yml`, `README.md`, `docs/reference/{testing,release,data-profiles}.md` y las specs `metrics`, `storage`, `install`, `release` y `self-update`.
- No se afloja ni se borra ningún test existente. La excepción de `binary.rs:725` se quita para que el test exija más, no menos.

## Decisión

**Cómo se lee la memoria en macOS.** Se usan llamadas de `libc`, que clawg-cli ya enlaza en Unix (`crates/clawg-cli/Cargo.toml:93-94`). Ninguna está marcada `deprecated` en libc 0.2.191:

- `proc_pid_rusage(getpid(), RUSAGE_INFO_V4)` da `ri_resident_size` (para `rss_bytes`), `ri_phys_footprint` (para `private_bytes`) y `ri_lifetime_max_phys_footprint` (para `private_peak_bytes`). `phys_footprint` es la memoria que el Monitor de Actividad muestra para el proceso, el equivalente de `PrivateUsage` en Windows.
- `getrusage(RUSAGE_SELF).ru_maxrss` da `rss_peak_bytes`. En macOS ya viene en bytes, no en KiB como en Linux.
- `proc_pidinfo(getpid(), PROC_PIDTASKINFO)` da `pti_threadnum` (para `threads`).
- Las entradas de `/dev/fd` dan `open_files`.

**Alternativas descartadas:**

- **`task_info` con `MACH_TASK_BASIC_INFO`.** Necesita `mach_task_self`, que libc marca `deprecated` y manda al crate `mach2`. Eso es una dependencia nueva para lo mismo que da `proc_pid_rusage`.
- **Dejar las métricas vacías en macOS.** Se descartó: en una Mac no se vería el consumo de memoria ni el pico de carga del modelo.

**Runner del release.** `macos-15`, fijado, porque `conventions.rs:1296` no admite `-latest` en `release.yml`. El CI sí usa `macos-latest`, igual que los otros dos sistemas en `ci.yml`.

**Versión mínima de macOS.** Hoy no se sabe cuál pide el ONNX Runtime que baja `ort-sys`. El primer CI en macOS (paso 1) la muestra: si el linker avisa que un objeto se compiló para una versión más nueva que la de destino, esa es la mínima. El paso 4 fija `MACOSX_DEPLOYMENT_TARGET` a ese valor en el build del release, y el README la nombra. Si no hay aviso, queda el mínimo por defecto de Rust para `aarch64-apple-darwin` (11.0). El valor elegido y su evidencia van al `Registro`.

## Pasos

Ningún test exclusivo de macOS se puede ver fallar en esta máquina. Por eso la rama se sube dos veces:

- **La primera vez** lleva los pasos 1 y 2a: el CI en macOS y los tests más estrictos, sin el código. Se espera rojo sólo en macOS, en los tests de H2 y H3, y ese rojo es la prueba de que fallaban. De ese mismo log sale también la versión mínima de macOS.
- **La segunda vez** lleva el resto, y CI tiene que dar verde en los tres sistemas.

1. **CI en macOS** (H1). Cambiar `conventions.rs:1470-1478` para que exija `os: [ubuntu-latest, windows-latest, macos-latest]`, con el nombre `..._runs_on_every_platform`, y verlo fallar en local. Después cambiar `ci.yml:42` y `cache.yml:37`, la spec `install` (`openspec/specs/install/spec.md:135`) y `docs/reference/testing.md:21,25`. Commit: `ci: run the suite on macOS`.
2. **Memoria del proceso en macOS** (H2, H3).
   - **2a.** Ampliar `the_sample_of_this_process_has_its_memory` a `any(target_os = "linux", target_os = "macos", windows)`, con una rama de macOS que exija los seis valores, y quitar la excepción de `binary.rs:725`. Commit: `test(metrics): require the process memory on macOS`. Se sube con el paso 1 y se ve el rojo en macOS.
   - **2b.** Escribir `os_sample` para `target_os = "macos"` en `process.rs`, con las llamadas de la Decisión, y dejar el `default()` para los Unix restantes. Actualizar los comentarios de `ProcessSample` (`process.rs:13-18`), la tabla y el hueco de `openspec/specs/metrics/spec.md:88-100,440`, la sonda del pico en `openspec/specs/storage/spec.md:810` y la lista de `docs/reference/data-profiles.md:20`. Commit: `feat(metrics): sample the daemon's memory on macOS`.
3. **`clawg update` en macOS** (H4, H5). Cambiar los dos tests de `eligibility.rs` para que acepten `aarch64-apple-darwin` y usen `x86_64-apple-darwin` como target sin release, y escribir el test de convención de H5. Verlos fallar. Después sumar el triple a `PUBLISHED_TARGETS`, y hacer que `STAMPED_TARGET` (`binary.rs:3969-3970`) diga `aarch64-apple-darwin` en macOS: hoy una copia de test de Mac dice ser de Linux. Actualizar la spec `self-update`. Commit: `feat(update): recognize the macOS release`. El test de H5 queda rojo hasta el paso 4, así que los dos commits van juntos en la segunda subida.
4. **Release de macOS** (H6). Ampliar `the_release_workflow_builds_only_the_cli_with_the_dist_mark` (runner `macos-15`, target, un paso con `otool -L` que no contenga `ldd`) y `the_release_workflow_publishes_last` (el asset nuevo), y verlos fallar. Después cambiar `release.yml`:
   - sumar la entrada de la matriz, con `MACOSX_DEPLOYMENT_TARGET` según la Decisión;
   - agregar el paso de enlace de macOS (`if: runner.os == 'macOS'`);
   - sumar el asset a `sha256sum`, a `subject-path` y a `gh release create`.

   Actualizar la spec `release` (R5 y el escenario del enlace) y `docs/reference/release.md:6`. Commit: `ci(release): build and publish the macOS binary`.
5. **README** (H7). Ampliar `the_readme_documents_the_install_and_update_path` y verlo fallar. Después:
   - agregar `clawg-aarch64-apple-darwin` a la lista de assets (`README.md:21`);
   - escribir una sección `### macOS` con `curl`, la verificación con `shasum -a 256 -c` sobre la línea del asset, `install -m 755` a `~/.local/bin`, cómo sumarlo al PATH en zsh, la cuarentena de una descarga del navegador, que sólo es para chip Apple y la versión mínima;
   - nombrar macOS donde `README.md:90` dice «en Linux»;
   - reescribir la nota de `README.md:223`;
   - sumar la desinstalación en Unix junto a la de PowerShell (`README.md:546-557`).

   Commit: `docs: install and update clawg on macOS`.
6. **Cierre.** Suite completa y los dos clippy en local (`--target-dir target-test`). Después la segunda subida, con CI en verde en los tres sistemas. Si macOS falla en algo que este plan no previó, se arregla dentro del alcance y se anota en `Registro`.

## Registro

- 2026-12-18: plan aprobado al pedir su implementación. Base `cc88e075` (`develop`), rama `feat/macos-support`. Las referencias de `Problema` se revisaron contra esa base y siguen en sus líneas.
- 2026-12-18: hechos en local los pasos 1, 2a, 2b y 3 (`12c2ad51`, `de1f5e7a`, `ff717c05`, `0965cdda`). Se adelantaron 2b y 3 antes de la primera subida sin perder el rojo: la primera subida lleva la rama sólo hasta `de1f5e7a`. El código de macOS de `os_sample` no se puede compilar en Windows; se revisaron sus tipos y clippy con un crate descartable que sólo dependía de `libc` 0.2.191, con `cargo +1.99.1 clippy --target aarch64-apple-darwin` (para eso se sumó el target `aarch64-apple-darwin` al toolchain 1.99.1 con `rustup target add`), y después se borró el crate. Desde `0965cdda`, `the_published_targets_are_the_ones_the_release_builds` queda en rojo hasta el paso 4, como estaba previsto. Se detuvo antes del paso 4, que necesita la versión mínima de macOS del primer CI.
- 2026-12-18: la rama se subió entera hasta `5b1b59ff` (PR #167 a `develop`), no sólo hasta `de1f5e7a`, así que el rojo de H2 y H3 en macOS no se llegó a ver. La primera CI dio el rojo previsto de `the_published_targets_are_the_ones_the_release_builds` en Linux.
- 2026-12-18: paso 4 hecho (`b1801270`). La versión mínima de macOS es 13.4. El log del primer CI en macOS no trae ningún aviso del linker, así que no sale de ahí. Sale de leer el archivo que baja `ort-sys` (`aarch64-apple-darwin.tar.lzma2`, ONNX Runtime 1.24.2, con su SHA-256 verificado): los 1136 objetos de `libonnxruntime.a` declaran `LC_BUILD_VERSION` con `minos 13.4`. El build del release fija `MACOSX_DEPLOYMENT_TARGET` en 13.4, y el paso de enlace de macOS imprime el `minos` del binario.
- 2026-12-18: en esa primera CI, macOS pasó `the_sample_of_this_process_has_its_memory` (H2) y falló un test que el plan no previó, `hook::tests::a_daemon_that_never_answers_gives_nothing_by_the_deadline`: con 300 ms de plazo, el hook nunca llegó a conectarse al daemon. La causa más probable está en el código: cada `build()` del cliente reqwest del daemon (`client.rs`, `loopback_http` y `socket_transport`) carga las CA del sistema con `rustls_native_certs::load_native_certs()`, y en macOS eso lee la configuración de confianza del llavero. El daemon habla HTTP plano, así que `ee3d6729` arma esos clientes con `tls_built_in_root_certs(false)`. Toca `crates/clawg-cli/src/client.rs`, fuera de la lista de archivos de `Hecho`, por la regla del paso 6. La confirma la segunda CI. Los tests de integración de macOS (H3 incluido) no corrieron: `cargo test` se cortó en el de la librería.
- 2026-12-18: el alcance (CI, release y update, sin `install.sh`) y las métricas de memoria implementadas los eligió la persona entre las alternativas planteadas.
- Ya hay tres cambios en `verify` (client-setup-antigravity, eval-instructions y topic-key-warning), y `openspec/ROADMAP.md` pide como mucho dos abiertos a la vez. Este se abre porque la persona lo pidió explícitamente; en el roadmap queda anotado al archivarlo.

## Verificación

Pendiente.
