# vector-int8 — Exploración

| Objetivo | Tamaño | Depende de | Estado |
|---|---|---|---|
| 1 y 3 (lo guardado cuesta menos), medido | L: cambia el formato de los vectores guardados, el contrato de embedding y las distancias con que se rankea | el paso 0 de [store-compaction](../store-compaction/exploration.md) (147); se mide como un brazo junto a [embedder-bakeoff](../embedder-bakeoff/exploration.md) (97) y re-embebe por [model-reembed](../model-reembed/exploration.md) (17) si hace falta | dormido: sube sólo con la condición de abajo |

**Tesis:** el vector float32 es la mitad de cada fila de `memory` (la investigación midió 1.639 de unos 3.200 B), y guardarlo en `int8[384]` lo deja en 384 B, también para lo ya guardado y para el índice de docs. Es la mayor ganancia de largo plazo y la única propuesta de almacenamiento que cambia el ranking, así que se decide midiendo con `rag-eval --diff` contra el golden propio y con el umbral fijado antes, y no con la cifra de otra fuente.

**Sube si**, con 147 y [docs-index-footprint](../docs-index-footprint/exploration.md) (148) aplicados, el paso 0 muestra que los bloques de `memory_vectors` son la mayor parte de `memory.db` y que el ritmo de crecimiento que queda sigue siendo un problema. Antes de eso, el crecimiento viene de huecos y copias, no de lo que pesa cada fila.

**De dónde sale.** Del hallazgo H6 de la investigación sobre el crecimiento del almacenamiento que describe [store-compaction](../store-compaction/exploration.md).

## Premisas de la investigación, verificadas contra `develop`

| Premisa | Resultado |
|---|---|
| Los vectores se guardan en float32 | **Cierta:** `memory_vectors` es `vec0(embedding float[384])` (`crates/clawg-core/migrations/V2__vectors.sql:6-7`) y `project_doc_vectors` también (`V12__project_docs.sql:36-39`) |
| sqlite-vec 0.1.9 cuantiza a int8 con `vec_quantize_int8` | **Cierta, pero con un rango fijo que esta investigación no consideró.** Sólo acepta `'unit'` (`sqlite-vec.c:1433-1461`) y reparte [-1, 1] en 256 pasos de 2/255, truncando (`:1465-1470`). Un vector normalizado de 384 dimensiones tiene componentes de unos ±0,05 en promedio (1/√384), que caen en unos 6 o 7 pasos: mucho más grueso que la cuantización calibrada por rango del artículo que se cita (97-99 % de calidad retenida). Si se cuantiza, la escala la calcula clawg sobre el rango real de sus vectores y no `vec_quantize_int8` |
| Cuantizar los vectores guardados no se evaluó antes | **Cierta.** `ideas.md` descartó fp16 y truncar por Matryoshka para el modelo y pospuso cuantizar los pesos del modelo (`openspec/ideas.md:182-183`); nada sobre los vectores guardados |
| La distancia exacta importa en otros lugares | **Cierta, y en más de los que cita.** El ranking lee la distancia L2 del KNN y de `vec_distance_l2` (`crates/clawg-core/src/memory/retrieval/search.rs:978-1014`), y un test exige que las dos sean idénticas (`lexical_scoring_distance_is_bit_identical_to_the_dense_knn_distance`, `search.rs:3630`). El piso de coseno 0,79 se calibró sobre los cosenos de e5 en float (`crates/clawg-core/src/memory/retrieval/score.rs:156-161`), y el detector de contradicciones tiene sus umbrales (`CONTRADICTION_THRESHOLD` 0,42, `NEAR_DUPLICATE_FLOOR` 0,10, `ESCALATE_BELOW` 0,40; `crates/clawg-core/src/memory/revision/contradiction.rs:38`, `:46`, `:64`). `crowding.rs:528` y `eval_api.rs:976` también miden distancias |
| Binario (`bit[384]`) no conviene con este modelo y búsqueda entre idiomas | **De acuerdo.** El cruce `es>en` ya es la debilidad medida del store (`openspec/config.yaml`, el contexto de `rag-eval`), y binario pierde más que int8 |

## Lo que pide antes de un plan

1. **Un brazo de `rag-eval --real --diff`** con los vectores de memorias y docs cuantizados con una escala calibrada, contra la línea base de `config.yaml`, leyendo las filas por par de idiomas. Necesita el modelo real y el golden de `docs/eval/`, que está fuera de git: va en local. El umbral se fija antes de medir (por ejemplo, ningún caso de R@5 perdido en `es>en` y menos de 6 casos moviéndose en contra en total, la regla de `--diff`).
2. **El detector de contradicciones** medido con `conflict-eval` sobre los mismos vectores, porque sus umbrales son de distancia.
3. **El contrato de embedding**: el formato del vector entra en el contrato que fija `the_embedding_contract_is_pinned` (`crates/clawg-core/src/memory/embedding/embedder.rs:1685`), y una base con vectores float tiene que seguir abriéndose (la regla de `config.yaml` sobre datos guardados). La migración puede cuantizar el float guardado en SQL o en Rust, sin pasar el modelo.

## Fuera de alcance

- Cuantizar los pesos del modelo: es otra idea, pospuesta en `ideas.md:182`.
- Quitar el vector de las filas `superseded` (H7 de la investigación): queda con [knn-prefilter](../knn-prefilter/exploration.md) (37), que ya estudia esas filas en la ventana del KNN (su opción A las saca del corte) y midió con revision-recheck (70) que quitarles el vector no movió la calidad. Lo que ahorra en disco es poco frente a 147 y 148: un vector por revisión.
