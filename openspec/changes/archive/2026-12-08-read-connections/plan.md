# read-connections — Plan

Corre en: local · Necesita a la persona: para medir sobre su store real, en sólo lectura

## Problema

Dos arranques de sesión vencieron sus 3 s sin contexto con la conexión del store ocupada: el 2026-11-27 (`POST /v1/projects` tardó 2,1 s, con 1 s de `db.probe_wait`) y el 2026-12-04 (3,55 s de `db.probe_wait`). La [exploración](exploration.md) atribuía la espera a una operación larga que ocupa la única conexión, y proponía como puerta medir de dónde venía (enfoque D) antes de darle a las lecturas una conexión propia (enfoque A).

## Medición

Se midió el 2026-12-08 sobre un store real de 0.105.1, en sólo lectura: el log del daemon, `metrics.db`, el registro de los hooks y una copia de `memory.db` hecha con `.backup`.

- El arranque vencido del 2026-12-04 tardó 2.958 ms. En ese minuto `db.probe_wait` fue de 3,55 s y `db.cache_miss` de 9.828. No hubo refresco de docs ni mantenimiento: la única operación en curso era el `POST /v1/projects` del propio hook.
- Otras esperas largas sin relación con HTTP (3,07 s y 3,05 s) muestran el mismo patrón de unos 9.700 misses. Hay 1.111 minutos con más de 5.000 misses, casi todos con `POST /v1/projects` y `POST /v1/sessions`.
- La tabla `memory` ocupa 9.941 páginas de 4 KiB (unos 39 MiB), y la caché de SQLite es la de defecto (unos 2 MB).
- La causa es una consulta del registro de un proyecto. `plan_in` (`crates/clawg-core/src/memory/projects/project.rs`) pregunta en cada registro si alguna fila de `memory` está bajo uno de los ids viejos del proyecto, con un predicado sobre `project_id` que ningún índice cubre: su plan es `SCAN memory`. Con la caché del sistema caliente tarda 27 ms y 9.949 misses; con la base fuera de memoria después de un rato sin uso tarda segundos.
- Sobre la copia, la misma consulta con `COALESCE(project_id, '')` usa `idx_memory_dedup` como índice de cobertura: lee 12 páginas y tarda 1,4 ms.

## Decisión

Se cierra sin código (enfoque D, la salida prevista si la espera no venía de compartir la conexión). Una conexión de lectura no habría evitado estos arranques: el registro escribe, corre en la conexión del escritor, y el hook lo espera antes de pedir el contexto (`crates/clawg-cli/src/hook.rs:825-834`). Lo que los vencía era una lectura que recorría la tabla entera, no una cola detrás de otra operación.

La consulta se arregló fuera de este cambio, en `98bfce40`, con un test que exige `idx_memory_dedup` en su plan (`project::tests::the_legacy_rows_lookup_reads_an_index_not_the_table`). Sale en 0.109.1.

Los enfoques A (un lector propio) y C (`/health` sin encolar trabajo) quedan en la exploración. Se reabre si, con 0.109.1 publicado, `clawg metrics health` sigue mostrando arranques sin contexto con la conexión ocupada.

## Registro

- 2026-12-08: medido sobre el store real en sólo lectura; la causa no es la conexión compartida. Cerrado sin código; el arreglo de la consulta va como un cambio chico aparte.

## Verificación

Sin código en este cambio, sin suite ni revisiones propias. El arreglo de la consulta pasó los tests de `memory::projects` y la suite completa con los dos clippy al cerrar la serie de 0.109.1. Queda por ver en uso real, con 0.109.1 publicado: que `clawg metrics health` no muestre más arranques vencidos por la conexión ocupada.
