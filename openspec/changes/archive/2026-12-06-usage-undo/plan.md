# usage-undo — Plan

Corre en: nube o local (se prueba con el embedder falso, sin el store real) · Necesita a la persona: para aprobar este plan

## Problema

Deshacer el borrado o la unión de un proyecto devuelve sus memorias, pero no su uso en `usage.db`.

- Borrar un proyecto deja sus filas de `response` y `clawg_call` con `project_id` NULL (`UsageDb::delete_project`, `crates/clawg-core/src/usage/store.rs:293-309`). El daemon lo llama cuando el borrado se escribe (`crates/clawg-cli/src/daemon/api/projects.rs:289-292`).
- Deshacer el borrado (`undo_delete_core`, llamado en `projects.rs:281-284`) restaura las memorias y no toca `app.usage`: el uso queda sin proyecto para siempre.
- Unir un proyecto mueve sus filas al que queda (`UsageDb::merge_project`, `store.rs:273-290`, vía `sessions_follow`, `crates/clawg-cli/src/daemon/api/sessions.rs:258-264`). Deshacer la unión (`projects.rs:221`) no las devuelve: quedan en el destino.
- Después del `UPDATE` no queda nada que diga qué filas eran del proyecto borrado, ni cuáles eran del origen de una unión. Para poder volver atrás hay que anotarlo en ese momento.

## Objetivo y fuera de alcance

Sirve al objetivo 4, el control del usuario: deshacer devuelve todo lo que el borrado o la unión cambiaron, también el uso.

Fuera de alcance:

- **Las sesiones de `metrics.db`.** Un borrado las elimina, no les saca el proyecto (`SessionLog::delete_project`, `crates/clawg-core/src/metrics/sessions.rs:468-481`). Devolverlas obliga a guardar las filas enteras, y `metrics.db` olvida por antigüedad de todos modos. Es un hueco anterior a este cambio y queda como límite en `specs/metrics`.
- **Las filas que se registran mientras el proyecto está borrado.** La pasada las deja sin proyecto, porque `project_of_folder` no da un proyecto borrado (`crates/clawg-core/src/usage/projects.rs:62-69`). Deshacer devuelve las filas que el borrado cambió, no las posteriores.
- **Las filas que el destino recibió después de la unión.** Se quedan en el destino, igual que sus memorias (`undo_merge_core`, `crates/clawg-core/src/memory/projects/merge.rs:610`).
- **La carrera ya conocida** entre una pasada y una unión o un borrado (límite de `specs/usage`).
- **Un proyecto borrado que vuelve por un save**, sin deshacer: su uso sigue sin proyecto.
- `clawg usage`, su reporte y el formato de la copia que se lleva a otro perfil no cambian.

## Hecho

- H1. Dado un proyecto con uso, cuando se lo borra y se deshace el borrado, entonces cada fila de `response` y de `clawg_call` que tenía MUST volver a ese proyecto → `usage::store::tests::undoing_a_delete_gives_its_rows_back`
- H2. Dada una unión de A en B, cuando se la deshace, entonces las filas que eran de A MUST volver a A → `usage::store::tests::undoing_a_merge_gives_the_source_its_rows`
- H3. Dada una unión de A en B, cuando se registran filas en B y se deshace la unión, entonces esas filas MUST quedar en B → `usage::store::tests::an_undone_merge_leaves_the_target_what_came_later`
- H4. Dada una fila anotada por un cambio que después pasó a otro proyecto, cuando se deshace ese cambio, entonces la fila MUST NOT moverse → `usage::store::tests::an_undo_leaves_a_row_that_moved_since`
- H5. Dada una unión de A en B y el borrado de B, cuando se deshace el borrado y después la unión, entonces las filas de A MUST volver a A → `usage::store::tests::a_delete_after_a_merge_is_undone_in_order`
- H6. Dado un registro anotado por un cambio N, cuando se anota otro cambio con el mismo número (una base de memorias restaurada reusa números), entonces el registro de antes MUST reemplazarse → `usage::store::tests::a_change_number_used_again_starts_its_journal_over`
- H7. Dado un `usage.db` escrito sin el registro de cambios, cuando se abre, entonces sus filas MUST seguir, su `user_version` MUST seguir en 1, y un borrado y su deshacer MUST funcionar sobre él → `usage::store::tests::a_record_without_the_journal_opens_and_keeps_its_rows`
- H8. Dada la copia de un registro con cambios anotados, cuando se importa en otro perfil, entonces el registro de cambios MUST NOT importarse → `usage::store::tests::an_import_carries_no_journal`
- H9. Dado el daemon, cuando se borra un proyecto por `POST /v1/projects/delete` y se lo deshace por la misma ruta, entonces su uso MUST volver a él → `crates/clawg-cli/tests/api.rs::undoing_a_project_delete_gives_its_usage_back`
- H10. Dado el daemon, cuando se une un proyecto por `POST /v1/projects/merge` y se deshace la unión, entonces el uso del origen MUST volver a él → `api.rs::undoing_a_project_merge_gives_its_usage_back`
- H11. Dado el daemon, cuando un deshacer es `dry_run` o se rechaza, entonces `usage.db` MUST NOT cambiar → `api.rs::an_undo_that_writes_nothing_leaves_the_usage_as_it_was`
- No cambia nada fuera de `crates/clawg-core/src/usage/store.rs`, `crates/clawg-cli/src/daemon/usage.rs`, `crates/clawg-cli/src/daemon/api/{projects,sessions}.rs`, sus tests, `openspec/specs/usage/spec.md`, `openspec/specs/metrics/spec.md` (el límite) y `docs/reference/data-profiles.md`.
- No se afloja ni se borra ningún test existente.

## Decisión

**Un registro de cambios en `usage.db`.** Una tabla nueva, `project_change`, con una fila por cada fila de uso que cambia: el tipo (`merge` o `delete`), el número del cambio en `memory.db` (`merge_id` o `delete_id`, que el daemon ya tiene en el informe: `MergeReport::merge_id`, `merge.rs:166`, y `DeleteReport::delete_id`, `project_delete.rs:189`), el proyecto que tenía la fila, la tabla y la clave de la fila (`agent`, id). Unir y borrar anotan y actualizan en la misma transacción. Deshacer devuelve las filas anotadas que siguen donde el cambio las dejó (en el destino, o sin proyecto) y después borra lo anotado: `memory.db` ya rechaza un segundo deshacer (`MergeError::Undone`, `DeleteError::Undone`).

| Alternativa | Por qué no |
|---|---|
| Al deshacer, volver a resolver el proyecto de cada fila sin proyecto por la carpeta de su sesión | `usage.db` no guarda carpetas (U3): no hay con qué resolver. |
| Un borrado que no toca `usage.db`, y el reporte lee el estado del proyecto en `memory.db` | El reporte deja de leerse sin el daemon y sin `memory.db` (U8). |

**El esquema sigue en 1.** La tabla nueva se suma con `CREATE TABLE IF NOT EXISTS`, como las demás (`store.rs:483-517`), y no cambia ninguna tabla que ya existe.

| Alternativa | Por qué no |
|---|---|
| Subir a esquema 2 | Un clawg de esquema 1 rechaza un archivo más nuevo (`check_version`, `store.rs:519-526`) y deja de registrar uso hasta que se actualiza: volver a una versión anterior perdería el uso de ese tiempo. Con la tabla agregada, ese clawg abre el archivo, la ignora y sigue registrando. Lo único que pierde es la anotación de lo que él mismo borre o una. |

**Una anotación que se cruza con otra.** Al anotar el cambio N se borra primero lo anotado bajo N: un `memory.db` restaurado de una copia vuelve a dar números que ya se usaron. Al deshacer, sólo se mueven las filas cuyo proyecto anotado es el del informe (el origen de la unión, o el proyecto borrado), así que una anotación vieja con el mismo número nunca lleva filas a otro proyecto.

## Datos y vuelta atrás

- **La migración:** ninguna sobre las tablas existentes. Abrir un archivo crea `project_change` si falta. Lo prueba H7, sembrando un archivo con el esquema 1 de hoy, sin la tabla, con filas.
- **El peso:** una fila de unos 100 bytes por cada fila de uso de un proyecto que se borra o se une. El deshacer la borra. Lo de un borrado que se purga queda, aunque ya no se puede deshacer: es sólo espacio.
- **La vuelta atrás:** un clawg anterior abre el archivo, ignora la tabla y sigue registrando. Si después se vuelve a esta versión, las uniones y los borrados que hizo el clawg anterior no tienen anotación, así que deshacerlos devuelve las memorias y no el uso, como hoy. Para sacar la tabla a mano: `sqlite3 <data>/usage.db "DROP TABLE project_change;"`.
- **`clawg backup`** copia el archivo entero (`copy_to`, `VACUUM INTO`, `store.rs:409-423`), con la tabla. **`clawg usage` hacia otro perfil** importa sólo `response`, `clawg_call` y `unread_line` (`import_attached`, `store.rs:459-473`): los números de cambio son de la base de memorias de este perfil y no significan nada en otra (H8).

## Pasos

1. H6 y H7 fallan, porque `project_change` no existe. Se agrega la tabla al esquema, y `merge_project` y `delete_project` reciben el número del cambio y anotan antes del `UPDATE`, en la misma transacción. También H8. → `feat(usage): journal the rows a project merge or delete changes`
2. H1 a H5 fallan, porque no hay cómo deshacer. Se agregan `UsageDb::undo_merge(merge_id, source, target)` y `UsageDb::undo_delete(delete_id, project_id)`. → `feat(usage): give a project its usage back when its merge or delete is undone`
3. H9 a H11 fallan, porque el daemon no llama al registro al deshacer. `UsageLink` pasa los números, `sessions_follow` y `delete_projects` los mandan, y los dos deshacer, cuando escriben y no son `dry_run`, llaman a `app.usage.undo_*`. → `feat(serve): undo a project's usage with its merge or delete`
4. Se actualizan la spec y la referencia: U5 y el límite de `specs/usage`, el límite de las sesiones en `specs/metrics` y el párrafo de `usage.db` en `data-profiles.md`. → `docs(usage): say that undoing a merge or a delete gives the usage back`

## Registro

- Plan aprobado por la persona el 2026-12-04.
- Paso 1: el daemon pasa ya los números de cambio a `UsageLink`. Al cambiar la firma de `merge_project` y `delete_project`, sin eso no compila. El paso 3 queda con lo que falta: llamar al registro al deshacer.
- Paso 1: H6 y H7 se prueban acá contra lo anotado (`project_change`). El paso 2 les suma el deshacer.
- Paso 1: se sumaron `a_merge_notes_the_rows_it_moves` y `a_delete_notes_the_rows_it_leaves_without_a_project`, que fijan qué se anota antes de que exista el deshacer.
- Paso 3: el test de H11 pasaba antes del cambio, porque hoy deshacer no toca `usage.db`, así que queda como guardia. Para comprobar que la guardia sirve, se hizo que el deshacer de prueba (`dry_run`) de un borrado escribiera: el test falló.
- Paso 3: el daemon de prueba de `tests/api.rs` abre el registro de uso sólo con `Harness::start_with_usage`. Los demás tests siguen sin él.
- Paso 4: `specs/metrics` no se tocó. Su SU7 ya dice que deshacer una unión o un borrado no devuelve las sesiones.
- Revisión: el daemon responde una unión, un borrado o un deshacer cuando terminó su escritura en `usage.db`. El plan no lo pedía, pero sin eso un deshacer pedido justo después de la unión podía no encontrar lo anotado (W2, abajo).

## Verificación

### Lo que se corrió

- En Windows, con `--target-dir target-test`, sobre `81e62d7b`: `cargo test --workspace --no-fail-fast`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo clippy -p clawg-cli -- -D warnings`, salida 0 los tres.
- Antes, sobre `bd9dee70`, una corrida de la suite falló en `daemon::api::portability::tests::shutdown_stops_a_job_in_writing_between_whole_notes` ("the job ends within the grace: Elapsed"), un archivo que este cambio no toca: corrido solo pasó 5 de 5, y la corrida completa siguiente salió con 0.
- Después de la ronda 2 cambiaron sólo `tests/api.rs` y `data-profiles.md`. Sobre `7a8c4aa9`, `cargo test --workspace --no-fail-fast` y `cargo clippy --workspace --all-targets -- -D warnings` salieron con 0.
- Mutaciones:
  - Con el deshacer de prueba (`dry_run`) de un borrado escribiendo, falla el test de H11 (paso 3).
  - Con el deshacer rechazado (`deleted_later`) de un borrado llamando al registro, falla H11: `msg_1` vuelve al proyecto.
  - Con el deshacer rechazado (`merged_later`) de una unión borrando lo anotado, falla H11: al deshacer después las dos uniones, `msg_app` queda en `web`.

### Revisión

Dos revisores en paralelo: `clawg review` con `grok-4.7-high` (Cursor estaba en su límite con el modelo de siempre) y `change-reviewer`. El informe de la ronda 1 de `change-reviewer` no se guardó: la tabla la reconstruye a partir de los commits que siguieron.

| Hallazgo | Ronda | Qué se hizo |
|---|---|---|
| `clawg review`: sin hallazgos | 1 | CLEAN |
| W2: `UsageLink` escribía en segundo plano y el daemon respondía antes, así que un deshacer pedido justo después de la unión, con la pasada reteniendo el registro, no encontraba lo anotado | 1 | `902ffdf7`: los cuatro métodos esperan su escritura, igual que `sessions_follow` y todas las rutas que la llaman. Lo prueba `a_project_merge_answers_once_its_rows_moved` |
| El test de H7 sembraba el archivo con el código de hoy y borraba la tabla | 1 | `fb9f6f6f`: escribe el esquema 1 de antes del registro (`SCHEMA_BEFORE_JOURNAL`), que la ronda 2 comparó con `c8a4b824^` |
| La referencia no decía cuándo responde el daemon ni cómo se vuelve atrás | 1 | `81e62d7b` |
| `clawg review`: sin hallazgos | 2 | CLEAN |
| W1: en H11, el deshacer rechazado de la unión no podía fallar (la fila ya no estaba en el destino) y no había un deshacer rechazado de un borrado con filas anotadas | 2 | `6bddadec`: un deshacer rechazado con `deleted_later` sobre una fila anotada, y al final se deshacen de verdad las dos uniones para comprobar que el rechazo no borró lo anotado. Las dos mutaciones de arriba lo hacen fallar |
| S1: H9 y H10 esperaban con `usage_becomes` | 2 | leen con `usage_is` justo después de cada respuesta (`6bddadec`) |
| S2: «once its write is in» exageraba el caso de una escritura que falla | 2 | dice que se registra y que la respuesta llega igual (`7a8c4aa9`) |
| S3: «a clawg from before it» nombraba dos cosas en el mismo párrafo | 2 | «before the table» y «before `usage.db`» (`7a8c4aa9`) |
| A la vista, de antes de este cambio: `record()` sigue escribiendo en segundo plano, y una corrida registrada justo antes de una unión puede escribirse después y quedar en el origen | 2 | no se toca: es la misma clase de carrera que `specs/usage` ya lista como límite para la pasada |

La ronda 2 terminó en CLEAN (`clawg review`) y WARNINGS (`change-reviewer`, por W1, arreglado después).

### Pendiente después de publicar

Nada que sólo una corrida local pueda comprobar: todo corre con el embedder falso. En uso real se puede deshacer una unión o un borrado de proyecto y mirar con `clawg usage` que su uso vuelve.
