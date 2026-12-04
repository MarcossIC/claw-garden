# usage-undo — Exploración

## Problema

Deshacer el borrado o la unión de un proyecto devuelve sus memorias, pero no su uso en `usage.db`:

- Borrar un proyecto deja sus filas de `response` y `clawg_call` con `project_id` NULL (`UsageDb::delete_project`, `crates/clawg-core/src/usage/store.rs:293`). Lo llama `delete_projects` cuando el borrado se escribe (`crates/clawg-cli/src/daemon/api/projects.rs:291`).
- `undo_delete_core` (`projects.rs:283`) restaura las memorias y no llama a `app.usage`, así que el uso queda sin proyecto para siempre.
- Unir un proyecto mueve sus filas al que queda (`sessions_follow`, `crates/clawg-cli/src/daemon/api/sessions.rs:262`). Deshacer la unión (`undo_merge_core`, `projects.rs:221`) no las devuelve: quedan en el destino.
- Las sesiones de `metrics.db` tienen el mismo hueco, ya desde antes de usage-record.

Después de un `UPDATE ... SET project_id = NULL` no se sabe qué filas eran del proyecto borrado, y después de una unión no se sabe cuáles eran del origen. Para volver atrás hay que guardar eso en el momento.

## Origen

La revisión de [usage-record](../archive/2026-12-04-usage-record/plan.md#verificación) (W5). La persona eligió el 2026-12-04 que deshacer devuelva el uso, y no dejarlo como límite.

## Enfoques para el plan

| Enfoque | A favor | En contra |
|---|---|---|
| Un diario en `usage.db` con el id del borrado o de la unión y las claves de las filas que cambió | El deshacer devuelve exactamente esas filas | Una tabla nueva: el esquema pasa a la versión 2, con su test que siembra la 1 |
| Al deshacer, volver a resolver el proyecto de cada fila sin proyecto por la carpeta de su sesión | Sin esquema nuevo | `usage.db` no guarda carpetas (U3): no hay con qué resolver |
| Un borrado que no toca `usage.db`, y el reporte lee el estado del proyecto en `memory.db` | Nada que deshacer | El reporte deja de leerse sin el daemon y sin `memory.db` (U8) |

El primero parece el único que cumple U3 y U8. El plan decide además si las sesiones de `metrics.db` entran en el mismo cambio.

## Hecho, en borrador

- Borrar un proyecto y deshacerlo devuelve a ese proyecto cada fila de uso que tenía.
- Unir dos proyectos y deshacerlo devuelve al origen las filas que eran suyas, y no las que se registraron en el destino después de la unión.
- Un `usage.db` de la versión 1 se abre y se migra sin perder filas.
