# memory-score-fusion — Plan

Corre en: local · Necesita a la persona: para aprobar este plan. La copia del snapshot de prod para las búsquedas reales ya la eligió (ver Registro)

## Problema

En la búsqueda de memorias el canal léxico sólo propone candidatos: `LEXICAL_CANDIDATE_SQL` selecciona `memory_fts.rowid` y usa `bm25(memory_fts)` sólo para ordenar y recortar a 20 (`crates/clawg-core/src/memory/retrieval/search.rs:696-712`), y `lexical_candidates` devuelve los ids sin puntaje (`search.rs:779-806`). El puntaje de cada fila sale del coseno reescalado contra el piso de 0,79 y de un bono de 1,0 que se enciende sólo por un identificador (`crates/clawg-core/src/memory/retrieval/score.rs:246-287`, la suma en `:259`). La magnitud del BM25 nunca entra.

[search-real-queries](../archive/2026-12-07-search-real-queries/plan.md) (157) midió el costo con las 343 búsquedas que los agentes hicieron con `search_memory` entre el 2026-10-25 y el 2026-12-07, sobre una copia de prod y con un juez (notas 0, 1 y 2):

- Los 10 primeros del canal léxico ordenados por `bm25` traen una memoria útil (nota 2) que la búsqueda de hoy no tiene entre sus 10 en 212 consultas (61,8 %).
- En 36 consultas la búsqueda de hoy no trae ninguna memoria útil entre los 10 primeros; ese canal encuentra una en 14.
- Sólo 2 de esas 14 nombran un identificador según `identifier_tokens` (`search.rs:819-837`). De las 343, 97 lo nombran. Un nombre con guiones o puntos (`claw-garden`, `0.90.0`) se parte en piezas que no cuentan (`fts_tokens`, `search.rs:662-666`).

El diseño de la fusión, sus alternativas y lo que ya se probó están en la [exploración](exploration.md).

## Objetivo y fuera de alcance

Que la magnitud del BM25 cuente en el puntaje de **todas** las búsquedas de memorias con texto, con un peso `w` que se elige midiendo. Sirve al objetivo 1: que lo guardado se encuentre.

Fuera de alcance:
- La búsqueda de docs (`search_project`) y el detector de contradicciones, que busca con `lexical: None` (`crates/clawg-core/src/memory/revision/contradiction.rs:173`).
- Qué términos generan candidatos (lexical-common-terms, 137) y las raíces (lexical-stemming, 139).
- El bono de identificador, que sigue igual.
- La abstención.
- El esquema: no hay migración.
- El contrato MCP. El texto que ve el agente cambia sólo en qué filas salen y en qué orden.

## Decisión

**Elegido: la suma convexa con el BM25 anclado al corpus, en todas las consultas con texto** (enfoque A de la exploración):

```
relevancia = (1 − w)·cos' + w·bm25' + bono
bm25'      = min(−bm25 / maxscore, 1)
maxscore   = min(top1 + avg, 6·avg)
```

- `cos'` y el bono son los de hoy.
- `top1` es el mejor BM25 (en valor absoluto) de los candidatos de esta consulta.
- `avg` es el puntaje de un término típico del índice: el idf medio ponderado por apariciones. Para un término con frecuencia 1 en una fila de largo medio, la fórmula de FTS5 (`k1 = 1,2`, `b = 0,75`) da exactamente su idf.
- Una fila que no está entre los candidatos léxicos tiene `bm25' = 0`. Con `w = 0` el puntaje es el de hoy, bit a bit.

Descartados:
- **Sólo con identificador (A″, y el bono por posición A‴).** Era la recomendación de la exploración, escrita sobre el golden sintético. Con las búsquedas reales rescata 2 de las 14 consultas fallidas. Lo eligió la persona.
- **Hacer antes 137.** Con las búsquedas reales agrega 2 rescates encima del canal de hoy, y la fusión puede medirse con el canal que existe. Quien aterrice segundo re-mide la base. Lo eligió la persona.
- **Normalizar por consulta (dividir por `top1`).** Premia al mejor match aunque sea malo (lexical-fusion, D1). El ancla del corpus es lo que arregla eso.
- **Rango recíproco.** Saca la relevancia de [0, 1], que es la escala del corte de 0,35, del piso y de «score 0». Lo rechazaron lexical-fusion y memory-rank-fusion con números.
- **Multiplicativo, `cos'·(1 + β·bm25')`.** No rescata una fila bajo el piso por sus palabras.

Decisiones de detalle, propuestas en la exploración y tomadas así:
- **`cos' = 0` cuenta igual (convexa pura).** Una fila bajo el piso con `bm25' > 0` deja de valer 0. Es el riesgo que miden U6 y R3.
- **`avg` por apariciones, y las constantes `+avg` y `6·avg` fijas.** No se barren: cada eje suma una fuente de ajuste.
- **El ancla se calcula a pedido**, en la primera búsqueda con texto. Se cachea en el `MemoryStore` y se recalcula cuando el número de filas del índice cambia más del 10 %. Así sirve también a `rag-eval`, que no corre el mantenimiento. Mientras no hay ancla, `bm25' = 0`.
- **El presupuesto léxico sigue en 20** (`search.rs:45`).
- **`RankedHit` no expone `bm25'`.** Ningún consumidor lo pide.
- **El rango de `w` es {0,1; 0,2; 0,3; 0,5}.** Se elige el menor que pasa la puerta, no el que maximiza.

## Hecho

- H1. Dado un `RawHit` con `bm25_norm > 0` y `bm25_weight = w > 0`, cuando se puntúa, entonces el score es mayor que el del mismo hit con `bm25_norm = 0` → `score.rs::the_bm25_term_raises_the_score`.
- H2. Dado `bm25_weight = 0`, cuando se puntúa cualquier hit, entonces el score es bit a bit el de hoy → `score.rs::a_zero_bm25_weight_scores_exactly_as_before`.
- H3. Dado un hit sin identificador, cuando se puntúa con cualquier `w` en [0, 1] y `bm25_norm` en [0, 1], entonces la relevancia no pasa de 1 → `score.rs::relevance_without_an_identifier_stays_within_one`.
- H4. Dado `top1 = avg`, cuando se normaliza el `top1`, entonces `bm25' = 0,5` → `score.rs::bm25_norm_is_half_when_the_best_match_is_typical`.
- H5. Dado un BM25 por encima de `6·avg`, cuando se normaliza, entonces `bm25' = 1` → `score.rs::bm25_norm_is_capped_at_one`.
- H6. Dado un store con filas, cuando se busca, entonces la consulta de candidatos devuelve `(rowid, bm25)` en el mismo orden que hoy → `search.rs::lexical_candidates_carry_their_bm25_in_bm25_order`.
- H7. La consulta de candidatos usa el mismo plan que hoy: `memory_fts` afuera y `memory` por rowid → `search.rs::the_lexical_candidate_query_is_driven_by_the_match`, que ya existe y sigue sin cambios.
- H8. Dada una fila que sólo trajo el KNN, cuando se puntúa, entonces su `bm25'` es 0 → `search.rs::a_dense_only_row_has_no_bm25_term`.
- H9. Dada una fila que sólo trajo el canal léxico, cuando se puntúa, entonces conserva su coseno real y suma su `bm25'` → `search.rs::a_lexical_only_row_keeps_its_cosine_and_adds_its_bm25`.
- H10. Dada una fila densa con BM25 alto y otra más cercana sin él, cuando `knn_one` ordena su ventana, entonces el BM25 ya entró en el orden → `search.rs::knn_one_orders_its_window_with_the_bm25_term`.
- H11. Dada una búsqueda sin texto, o con el canal léxico apagado, cuando se busca con `w > 0`, entonces el orden es el de `w = 0` y cada score es `(1 − w)` veces el de `w = 0` → `search.rs::no_bm25_term_without_query_text_or_lexical_channel`.
- H12. Dadas dos consultas sobre el mismo store, cuando se calcula el ancla, entonces es la misma, y coincide con el idf medio por apariciones calculado a mano → `bm25_anchor.rs::the_bm25_anchor_is_the_occurrence_weighted_mean_idf`.
- H13. Dado un ancla en caché, cuando el índice crece más del 10 %, entonces la siguiente búsqueda la recalcula → `bm25_anchor.rs::the_bm25_anchor_refreshes_when_the_index_grows`.
- H14. Dado `--sweep-bm25-weight 0.1 --sweep-bm25-weight 0.3`, cuando se arma la grilla, entonces cada punto lleva su peso en `EvalScoringConfig` y en su slug → `rag-eval/main.rs::a_bm25_weight_sweep_builds_one_point_per_weight`; el parseo, el rango [0, 1] y las exclusiones, en `rag-eval/cli.rs` (`sweep_bm25_weight_*` y las listas de exclusión de `--agent-view`, `--docs`, `--lexical-only` y `--follow-up`); el traslado a `ScoringConfig`, en `eval_api.rs::with_bm25_weight_overrides_only_the_bm25_weight`.
- H15. El valor por defecto de `bm25_weight` es el `w` elegido por la Medición, o 0 si ninguno pasa → `score.rs::scoring_config_default_literals`.
- H16. El detector de contradicciones y `search_project` quedan iguales → sus tests existentes, sin tocar.
- No cambia nada fuera de `crates/clawg-core/src/memory/retrieval/` (`score.rs`, `search.rs`), `crates/clawg-core/src/memory/store/` (la caché del ancla), `crates/clawg-core/src/eval_api.rs`, `crates/clawg-eval/src/bin/rag-eval/`, `openspec/specs/retrieval/spec.md`, `openspec/specs/eval/spec.md` y esta carpeta.
- No se afloja ni se borra ningún test existente.

## Medición

Todo con el modelo real, en el build de depuración de `target-test`. La base se mide en el commit de partida, con el código del paso 4 y `w = 0`. Los umbrales se fijan acá, antes de mirar ninguna corrida, y no se mueven.

**Sintéticos (`rag-eval --real`), como guarda de regresión.** Golden de 46 casos (`docs/eval/golden.json`, sha256 `363d3e08…`) y golden ampliado (`docs/eval/golden-expanded.json`, sha256 `855c64b9…`, semilla 7), en corrida normal y en `--agent-view`.

| # | Métrica | Umbral |
|---|---|---|
| U0 | Con `w = 0`, `rag-eval --diff` contra la base de antes del paso 1 (en el commit de partida) | vacío en los dos golden, normal y `--agent-view` |
| U1 | `lexical_related`: `all_hit_rate` de `--agent-view` | no baja de la base re-medida |
| U2 | `lexical`: la fila del identificador primera | 30 de 30, R@5 ≥ 0,90 y MRR ≥ 0,80 |
| U3 | Golden de 46, `--diff` de recall@5 y de `search.found` | más casos mejores o iguales que peores, a lo sumo 2 peores y ninguna primaria `regressed` |
| U4 | Ampliado: R@5 de `natural`, `multi_ref`, `high_importance`, `low_importance` y `long` | no baja en ningún subconjunto |
| U5 | `importance_rank_dominance` del barrido | no sube sobre la base |
| U6 | Tokens medios de `search_memory` y de `recall_context` en el golden de 46 | a lo sumo +10 % sobre la base |
| U7 | Latencia p99 de `--agent-view` en el golden de 46 | a lo sumo +20 % sobre la base |
| U8 | Confirmación con otra semilla: un ampliado de `golden-mine synth --seed 8`, al `w` elegido | U2 y U4 se cumplen también ahí |

**Búsquedas reales, como la medición de la ganancia.** La misma tubería de 157 (`docs/eval/real-queries/`, ignorada por git), sobre una copia nueva del mismo snapshot (`~/.clawg/backups/memory-2026-12-07T02-04-04.545Z-pre-migration.db`) en un home temporal, con el daemon de `target-test`, `--profile dev` y `--port 0`. Prod no se abre. Se corre la base y cada `w` del rango. El juez (Sonnet, la misma consigna `judge.md`, a ciegas) califica sólo los pares consulta–memoria que todavía no tienen nota en `qrels.jsonl`. Lo que ve el agente es la búsqueda con el corte de 0,35, recortada al `limit` de la llamada, como en 157.

| # | Métrica | Umbral |
|---|---|---|
| R1 | Consultas cuyo resultado visible tiene una memoria con nota 2 | mejoran al menos 6 consultas más de las que empeoran, con p < 0,05 (prueba de signos exacta, la misma regla que `rag-eval --diff`) |
| R2 | nDCG@10 medio, con las notas graduadas | no baja de la base |
| R3 | Filas visibles por consulta y caracteres visibles por consulta, en promedio | a lo sumo +10 % sobre la base |

**Regla de decisión:** el valor por defecto es el menor `w` del rango que cumple U1 a U8 y R1 a R3. Si ninguno los cumple, `w` queda en 0. La persona decide entonces si el código se queda (con `w = 0` es inerte) o se revierte. Si un umbral falla, se anota tal cual y no se mueve.

Elegir `w` mirando las búsquedas reales es ajustarse a ellas. Lo acotan el rango de cuatro valores, el desempate por el menor `w` y la confirmación sintética con otra semilla (U8).

## Pasos

1. `score.rs`: `ScoringConfig.bm25_weight` (0 por defecto), `RawHit.bm25_norm` y la fórmula convexa. Tests H1, H2 y H3, que fallan primero.
2. `score.rs`: la normalización `bm25_norm(bm25, top1, avg)`, pura. Tests H4 y H5.
3. El ancla: la función que lee `fts5vocab` (`row`) y el número de filas del índice, y su caché en el `MemoryStore`, como `knn_latency`. Tests H12 y H13.
4. `search.rs`: la consulta de candidatos devuelve `(rowid, bm25)`. El canal léxico corre antes del KNN. El mapa `rowid → bm25'` llega a `knn_one` y a `score_lexical_candidates`. Tests H6 a H11. La spec `retrieval` cambia en el mismo commit: el término nuevo y la definición de «fila de score 0».
5. `eval_api.rs` y `rag-eval`: `EvalScoringConfig.bm25_weight` y el eje `--sweep-bm25-weight`, con el molde de `--sweep-cos-floor` (commit `41157033`). Test H14. La spec `eval` cambia en el mismo commit.
6. Medir la base y U0 en ese commit; después el barrido sintético. Sin commit: va a `Registro`.
7. Correr las búsquedas reales con la base y cada `w`. Cada `w` es un build de `target-test` con el valor por defecto cambiado sin commitear, y se restaura con `git checkout` al terminar. Juez sobre los pares nuevos. Sin commit: va a `Registro`.
8. Fijar el valor por defecto según la regla de decisión. Test H15. Commit.
9. Cierre: la suite y los dos clippy. Revisión con `clawg review` y `change-reviewer` en paralelo. Verificación y archivo.

## Datos y vuelta atrás

No toca datos guardados: ni el esquema, ni los identificadores, ni el contrato de embedding. El índice FTS ya existe (V8). Volver atrás es poner `bm25_weight = 0`, que es bit a bit el puntaje de hoy (H2), o revertir los commits.

## Registro

- 2026-12-07: reabierto desde el archivo, después de que 157 lo dejara pasar a su puerta con código.
- 2026-12-07: la persona eligió aplicarlo a todas las búsquedas, no sólo a las que nombran un identificador. También eligió medirlo con los golden sintéticos y con las búsquedas reales. Esa segunda elección incluye copiar otra vez el snapshot `pre-migration` de prod a un home temporal (prod no se abre) y gastar en el juez.
- 2026-12-07: exploración del código en `develop` (0.107.0, `2c40cef5`). Desde el 2026-11-20 ningún commit cambió el puntaje, el orden ni el recorte. Lo que la exploración describe vale; sólo se movieron las líneas, y las de este plan son las actuales.
- 2026-12-07: lo que `rag-eval` no mide y la exploración pedía:
  - `withheld` no se registra. U6 queda con los tokens, y R3 cuenta las filas visibles en las búsquedas reales.
  - `--diff` no compara `all_hit_rate`, así que U1 se lee del archivo de resultados.
  - `--diff` no corta por subconjunto, así que U4 se lee de `by_subset`.
  - La latencia es la de pared alrededor de la búsqueda, no `search.duration` del daemon.
- 2026-12-07: la persona aprobó el plan.
- 2026-12-07: paso 1 en `fcccf26f`.
- 2026-12-07: los pasos 2, 3 y 4 van en un solo commit. La normalización y el ancla no tienen otro uso hasta que la búsqueda las llama, y un build sin tests da `dead_code`, que en este repositorio es un error.
- 2026-12-07: el ancla vive en su propio módulo, `retrieval/bm25_anchor.rs`, y sus tests usan una conexión de SQLite con una tabla FTS5 del mismo nombre, sin abrir el store. H12 y H13 quedaron ahí, no en `search.rs`.
- 2026-12-07: H11 decía «los scores son los de `w = 0`». Eso es falso por la fórmula: sin `bm25'` la relevancia es `(1 − w)·cos'`. El orden y el corte relativo no cambian, porque escalan todo por igual. H11 se corrigió para decir eso.
- 2026-12-07: los tests de los pasos 3 y 4 se escribieron antes del código, pero se corrieron recién con el código puesto. Para comprobar que detectan el error, se rompió el código a propósito en una corrida y fallaron: los dos del ancla sin el piso del idf y sin el refresco, y H9 y H10 sin la asignación del `bm25'`.
- 2026-12-07: pasos 2 a 4 en `e5b3e980`.
- 2026-12-07: `--agent-view` excluye los barridos porque el daemon puntúa con el valor por defecto. Por eso U1, U6 y U7 a cada `w` se miden con los mismos builds del paso 7, con el valor por defecto cambiado sin commitear, y no con `--sweep-bm25-weight`.
- 2026-12-07: `lexical_candidates` devuelve los ids y, con peso mayor que 0, el `bm25'` de cada uno ya normalizado. Con peso 0 no lee el ancla, así que la búsqueda hace el mismo trabajo que antes. Si el ancla no se puede leer, el término no suma y los candidatos llegan igual.

## Verificación

Pendiente.
