# snapshot-footprint — Exploración

| Objetivo | Tamaño | Depende de | Estado |
|---|---|---|---|
| transversal (el directorio del perfil acotado) | L: un formato nuevo de snapshot que leen `restore`, `update`, `purge` y `doctor`, y una dependencia nueva | 147 y [docs-index-footprint](../archive/2026-12-06-docs-index-footprint/exploration.md) (148) aplicados; es la etapa 3 del [ROADMAP](../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029) | en cola, con la puerta de la meta |

**Tesis:** cada snapshot es una copia entera de `memory.db`, así que `backups/` pesa varias veces la base y crece con ella: cada MB que se agrega a la base se paga una vez más por cada copia que se conserva. 147 y 148 achican cada copia nueva sin tocar el formato, pero no cambian el multiplicador. Comprimir lo baja de 1,5 a 2,5 veces según la investigación, y es la etapa que más acerca la proyección a la meta de 2 GB a fines de 2029 después de las dos primeras.

**Sube si**, con 147 y 148 aplicados, la proyección del [ROADMAP](../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029) a fines de 2029 sigue pasando los 2 GB. Mientras tanto, la parte D (abajo) se puede aplicar ya, sin código.

**De dónde sale.** Del hallazgo H4 de la investigación sobre el crecimiento del almacenamiento que describe [store-compaction](../archive/2026-12-06-store-compaction/exploration.md).

## Premisas de la investigación, verificadas contra `develop`

| Premisa | Resultado |
|---|---|
| Cada snapshot es una copia entera sin comprimir | **Cierta.** `snapshot_into` corre `VACUUM INTO` a un `.db.tmp` y lo renombra (`crates/clawg-core/src/memory/store/backup.rs:362-395`). La copia no lleva páginas libres, pero sí los huecos dentro de los bloques de `vec0` (147) |
| Se guardan hasta 5 automáticos más el último de cada motivo, unos 10 | **Cierta, y el techo es algo mayor.** `to_prune` conserva los 5 automáticos más nuevos (`AUTO_KEEP`, `backup.rs:298`) y, aparte, el más nuevo de cada motivo (`:305-328`). Hay 9 motivos automáticos (`Reason`, `:129-150`; sólo `Manual` no lo es, `:181-183`), así que pueden quedar hasta 13 copias automáticas |
| Los `manual` nunca se podan | **Cierta:** `to_prune` sólo elige automáticos (`backup.rs:308`), y es a propósito: `clawg backup` es la copia que pidió la persona |
| Comprimir afecta a `restore`, `doctor` y `backups_holding` | **Cierta, y a más.** Abren o eligen snapshots por nombre: `restore` (`backup.rs:419-436`), el `update` que vuelve al `pre-migration` cuando una actualización falla (`crates/clawg-cli/src/update/effects.rs:110-115`, `update/plan.rs:273`), `purge`, que abre cada snapshot como base para decir cuáles todavía guardan lo purgado (`backups_holding_any` y `backups_holding_reasons`, `crates/clawg-core/src/memory/upkeep/secrets.rs:466-520`, con `open_for_probe`), `doctor` (`crates/clawg-cli/src/doctor/mod.rs:172`) y `revision-eval` (`crates/clawg-eval/src/bin/revision-eval/warned.rs:71`). El nombre termina en `.db` y `parse_snapshot_name` lo exige (`backup.rs:234-235`) |
| zstd ya está en el árbol de dependencias | **Falsa.** `Cargo.lock` no tiene ningún crate de compresión (`zstd`, `flate2`, `lz4`, `xz`): sería una dependencia nueva, con su código en C |

## Enfoques

**A. 147 y 148 primero (va siempre, y es previo).** Cada snapshot nuevo pesa lo que pese `memory.db` compacta. Los viejos salen solos por la poda a medida que entran nuevos, salvo los `manual` y el último de cada motivo raro.

**B. Comprimir al escribir (`.db.zst`) (recomendado si la puerta abre).** La investigación midió 1,5 a 2,5 veces con zstd nivel 3 en décimas de segundo; los vectores float32 casi no comprimen y el texto sí. Pide un nombre nuevo que `parse_snapshot_name` acepte, descomprimir a un archivo temporal en cada lector de arriba (y espacio libre para eso), y decidir si se comprimen los snapshots que ya existen. Un snapshot deja de abrirse directo con `sqlite3`.

**C. Dejar el índice de docs fuera de los snapshots.** Es derivado del disco, y con muchas raíces es buena parte de la base. Pero `VACUUM INTO` no excluye tablas: habría que abrir la copia, vaciar esas tablas y compactarla otra vez, y después de un `restore` el índice se rehace entero re-embebiendo (la medición de [docs-index-cost](../archive/2026-10-31-docs-index-cost/proposal.md) dio 2.407 s en debug para 17.584 pasajes). Se descarta salvo que el paso 0 muestre que el índice de docs es la mayor parte de cada copia.

**D. Compresión del sistema de archivos sólo sobre `backups/` (operativa, ya).** NTFS (`compact /c` sobre la carpeta), btrfs (`chattr +c`) y APFS comprimen archivos de forma transparente. Sobre la base viva fragmentan y encarecen cada escritura del WAL, y por eso se descartan ahí. Sobre los snapshots, que se escriben una vez y casi no se leen, no hacen daño, y ningún lector de arriba cambia. Ahorra lo mismo que B en los sistemas que la soportan (ext4 no). Va en [docs/reference/data-profiles.md](../../../docs/reference/data-profiles.md) como un paso que se recomienda, y no reemplaza a B, que vale en cualquier sistema.

## Diseño de B, para el plan

- Escribir el `VACUUM INTO` al `.db.tmp` como hoy, comprimirlo a `.db.zst.tmp` y renombrar. El snapshot sin comprimir no queda.
- Un solo lugar que abre un snapshot: `open_snapshot(path) -> (Connection, TempGuard)` descomprime a un temporal en el mismo `backups/` cuando el nombre termina en `.zst`. Los lectores de arriba que abren un snapshot pasan por ahí, y `parse_snapshot_name` acepta las dos terminaciones.
- Los snapshots que ya existen se comprimen en una pasada del mantenimiento, de a uno, sin borrar ninguno.
- El espacio libre para descomprimir se comprueba antes, como ya hace `restore` con la copia.
- Medición: el tamaño de `backups/` antes y después sobre una copia del directorio real, y el tiempo de `restore` y de `purge` con snapshots comprimidos.

## Fuera de alcance

Borrar snapshots que hoy se conservan, bajar `AUTO_KEEP` o podar los `manual`: un snapshot es la vuelta atrás de una operación, y este trabajo no quita ninguna.
