# storage-extras — Exploración

| Objetivo | Tamaño | Depende de | Estado |
|---|---|---|---|
| transversal (el directorio del perfil acotado) | tres partes independientes: S (C), M (A), L (B) | la etapa 5 del [ROADMAP](../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029): cada parte tiene su puerta y ninguna depende de las otras | en cola, con puerta por parte |

**Tesis:** tres hallazgos de la investigación sobre el crecimiento del almacenamiento (H7, H8 y H9, ver [store-compaction](../archive/2026-12-06-store-compaction/exploration.md)) ahorran poco frente a las etapas 1 a 4, y la forma en que los proponía tenía un costo que no se justificaba. Ninguno se tira: cada uno tiene acá una alternativa más barata que conserva la mayor parte del ahorro, y una puerta medible que dice cuándo vale la pena. Se juntan en un cambio porque comparten el momento (después de las etapas grandes) y la medición (el paso 0 repetido), pero cada parte se planifica y se mergea sola.

## Parte A: el vector de las filas `superseded` (H7)

**Lo que proponía la investigación:** borrar el vector al pasar una fila a `superseded` y re-embeberla al revivirla.

**Por qué no así:** revivir pasa en caminos que no cargan el modelo. El mantenimiento revive revisiones ocultas con SQL (`revive_hidden_revisions`, `crates/clawg-core/src/memory/upkeep/maintenance.rs:262`), y las disputas también (`REVIVE_SQL`, `crates/clawg-core/src/memory/revision/dispute.rs:345`, usado en `:447` y `:454`). Una fila revivida sin vector quedaría fuera del canal denso sin que nada lo note.

**Alternativa planificable:** borrar el vector al pasar a `superseded`, como proponía, pero hacer que revivir no dependa del modelo. Una fila viva sin vector se registra como pendiente, y una pasada con el modelo cargado la re-embebe. La pasada es la misma forma que ya tiene el barrido de vectores huérfanos, pero al revés: filas vivas sin vector en lugar de vectores sin fila viva. Mientras espera, la fila se sigue encontrando por el canal léxico. Como efecto, las revisiones dejan de ocupar la ventana del KNN, que es lo que estudia [knn-prefilter](../knn-prefilter/exploration.md) (37), y revision-recheck (70) midió que quitarles el vector no movió la calidad.

**Puerta:** el paso 0 cuenta `SELECT count(*) FROM memory WHERE status = 'superseded'`. Sube si esas filas, a 1.536 B cada una (384 B con la etapa 4), pesan más del 5 % de `memory.db`.

## Parte B: columnas repetidas en `memory` (H8)

**Lo que proponía la investigación:** pasar `content_hash` a BLOB y normalizar `agent_id` y `project_id` a enteros, unos 100 a 150 B por fila más los índices.

**Por qué no así:** normalizar los ids cambia identificadores guardados que leen casi todas las consultas, con la migración y el test de datos viejos que exige `openspec/config.yaml`. El ahorro, alrededor del 10 % de la tabla, no paga ese riesgo.

**Alternativa planificable:** sólo el hash. `content_hash` es un SHA-256 en hex de 64 B, y está además en `idx_memory_dedup` (`crates/clawg-core/migrations/V6__content_hash.sql:14-16`). Como BLOB de 32 B ahorra unos 64 B por fila entre la tabla y el índice, sin tocar ningún identificador. El hash lo calcula una UDF (`content_hash`), y lo leen unos 20 archivos de `clawg-core`. La migración convierte con `unhex()`, que el SQLite incluido (3.54.1) trae. Es M porque cambia una columna guardada.

**Puerta:** el paso 0 da el peso de `memory` y de `idx_memory_dedup`. Sube si la tabla `memory` con sus índices es más de la mitad de `memory.db` después de las etapas 1 a 4, es decir, cuando los vectores ya no dominan.

## Parte C: el log del daemon (H9)

**Lo que proponía la investigación:** rotar `serve.log` por tamaño mientras el daemon corre.

**Por qué no así, tal cual:** el daemon no escribe el log con un escritor propio. Hereda el archivo como stdout y stderr, así que sus pánicos y lo que imprime ONNX Runtime van ahí, y no se puede reabrir con otro nombre (`crates/clawg-cli/src/serve_log.rs:4-7`; se abre en `client.rs:1783`).

**Alternativa planificable:** copiar y truncar en el lugar. El mantenimiento del daemon, cuando `serve.log` pasa `SERVE_LOG_LIMIT` (`serve_log.rs:14`), copia el archivo a `serve.log.1` con la misma rotación de tres archivos y lo trunca a 0 en su lugar. Como se abrió en modo append, lo próximo que se escriba va al principio, sin reabrir nada. Se pierde a lo sumo lo que se escriba entre la copia y el truncado. Es S, con un test que trunca un archivo abierto en append en los dos sistemas.

**Puerta:** el paso 0 da el tamaño de `logs/`. Sube si pasa los 30 MiB que la rotación de hoy promete, o si un daemon suele correr más de una semana sin reiniciarse.

## Lo que queda fuera, con su razón

- **Compresión transparente de la base viva** (sqlite-zstd, ZIPVFS) **u otro motor:** lo que crece son huecos, copias y un texto duplicado, que cualquier motor tendría con el mismo uso. Los vectores float32 casi no comprimen. Su alternativa son las etapas 1 a 4, y para `backups/` la compresión del sistema de archivos que describe [snapshot-footprint](../snapshot-footprint/exploration.md).
- **Vectores binarios (`bit[384]`):** su alternativa es int8 calibrado ([vector-int8](../vector-int8/exploration.md)).
