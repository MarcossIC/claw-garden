# vector-int8 — Exploración

| Objetivo | Tamaño | Depende de | Estado |
|---|---|---|---|
| 1 y 3 (lo guardado cuesta menos), medido | L: cambia el formato de los vectores guardados, el contrato de embedding y las distancias con que se rankea | 147, 148 y, si abrió, [snapshot-footprint](../snapshot-footprint/exploration.md) (149); es la etapa 4 del [ROADMAP](../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029). Se mide como un brazo junto a [embedder-bakeoff](../embedder-bakeoff/exploration.md) (97) | en cola, con la puerta de la meta y la de `rag-eval` |

**Tesis:** el vector float32 es la mitad de cada fila de `memory` (la investigación midió 1.639 de unos 3.200 B), y guardarlo en `int8[384]` lo deja en 384 B, también para lo ya guardado y para el índice de docs. Es la mayor ganancia de largo plazo y la única propuesta de almacenamiento que cambia el ranking, así que se decide midiendo con `rag-eval --diff` contra el golden propio y con el umbral fijado antes, y no con la cifra de otra fuente.

**Sube si**, con las etapas 1 a 3 aplicadas, la proyección del [ROADMAP](../../ROADMAP.md#almacenamiento-2-gb-a-fines-de-2029) a fines de 2029 sigue pasando los 2 GB, o si se quiere bajar de la meta. La medición de calidad (abajo) se puede correr antes, en local, porque no cambia el producto. Así, cuando la puerta abra, ya se sabe si int8 pasa.

**De dónde sale.** Del hallazgo H6 de la investigación sobre el crecimiento del almacenamiento que describe [store-compaction](../archive/2026-12-06-store-compaction/exploration.md).

## Premisas de la investigación, verificadas contra `develop`

| Premisa | Resultado |
|---|---|
| Los vectores se guardan en float32 | **Cierta:** `memory_vectors` es `vec0(embedding float[384])` (`crates/clawg-core/migrations/V2__vectors.sql:6-7`) y `project_doc_vectors` también (`V12__project_docs.sql:36-39`) |
| sqlite-vec 0.1.9 cuantiza a int8 con `vec_quantize_int8` | **Cierta, pero con un rango fijo que esta investigación no consideró.** Sólo acepta `'unit'` (`sqlite-vec.c:1433-1461`) y reparte [-1, 1] en 256 pasos de 2/255, truncando (`:1465-1470`). Un vector normalizado de 384 dimensiones tiene componentes de unos ±0,05 en promedio (1/√384), que caen en unos 6 o 7 pasos: mucho más grueso que la cuantización calibrada por rango del artículo que se cita (97-99 % de calidad retenida). Si se cuantiza, la escala la calcula clawg sobre el rango real de sus vectores y no `vec_quantize_int8` |
| Cuantizar los vectores guardados no se evaluó antes | **Cierta.** `ideas.md` descartó fp16 y truncar por Matryoshka para el modelo y pospuso cuantizar los pesos del modelo (`openspec/ideas.md:182-183`); nada sobre los vectores guardados |
| La distancia exacta importa en otros lugares | **Cierta, y en más de los que cita.** El ranking lee la distancia L2 del KNN y de `vec_distance_l2` (`crates/clawg-core/src/memory/retrieval/search.rs:978-1014`), y un test exige que las dos sean idénticas (`lexical_scoring_distance_is_bit_identical_to_the_dense_knn_distance`, `search.rs:3630`). El piso de coseno 0,79 se calibró sobre los cosenos de e5 en float (`crates/clawg-core/src/memory/retrieval/score.rs:156-161`), y el detector de contradicciones tiene sus umbrales (`CONTRADICTION_THRESHOLD` 0,42, `NEAR_DUPLICATE_FLOOR` 0,10, `ESCALATE_BELOW` 0,40; `crates/clawg-core/src/memory/revision/contradiction.rs:38`, `:46`, `:64`). `crowding.rs:528` y `eval_api.rs:976` también miden distancias |
| Binario (`bit[384]`) no conviene con este modelo y búsqueda entre idiomas | **De acuerdo.** El cruce `es>en` ya es la debilidad medida del store (`openspec/config.yaml`, el contexto de `rag-eval`), y binario pierde más que int8 |

## Diseño: int8 con una escala propia

`vec_quantize_int8(..., 'unit')` es demasiado gruesa (arriba), así que se descarta como cuantizador, pero no la idea. La alternativa es que clawg cuantice:

- **Una escala global, no por dimensión.** `q = round(x · s)`, recortado a [-127, 127], con `s = 127 / c` y `c` un percentil alto (por ejemplo, p99,9) del valor absoluto de las componentes de los vectores guardados. Con una sola escala, la distancia L2 entre dos vectores int8 es aproximadamente `s` veces la distancia float: el redondeo y el recorte a [-127, 127] mueven cada componente y cambian la norma, así que los vectores cuantizados ya no son exactamente unitarios. El ranking por distancia se conserva salvo ese error, y el piso de coseno y los umbrales del detector se traducen con una fórmula aproximada (`cos ≈ 1 − (d / s)² / 2`, que vale para vectores normalizados), sin recalibrarlos a ojo. La traducción no es exacta: el error de cada umbral traducido se mide sobre los vectores guardados (la diferencia entre el coseno float y el que da la fórmula, cerca de cada umbral) como parte de la medición de abajo. Una escala por dimensión ganaría precisión, pero deformaría la L2 que calcula `vec0`.
- **La consulta se cuantiza con la misma `s`.** `s` se guarda en el contrato de embedding: cambiar de modelo o de escala es un re-embebido, como hoy un cambio de modelo.
- **La migración cuantiza los float ya guardados.** Se hace en Rust por tandas, sin pasar el modelo: lee cada blob float, lo escribe int8 en una `vec0` nueva con el mismo `rowid` (la reconstrucción de 147) y deja el snapshot `pre-migration` como vuelta atrás.
- **El test de paridad** (`search.rs:3630`) sigue valiendo: compara el KNN contra `vec_distance_l2` sobre la misma columna, que pasa a ser int8 en los dos lados.

**Variantes, por riesgo creciente:**

1. **Sólo el índice de docs.** Es derivado del disco y su búsqueda fusiona por rangos, sin piso de coseno ni detector (`openspec/specs/project-docs/spec.md:516`). Se mide con el golden de docs de [docs-search-quality](../archive/2026-10-31-docs-search-quality/proposal.md). Es el primer paso.
2. **Las memorias.** Con el brazo completo de abajo.

**Lo que se descarta, con su razón:** `rescore` de sqlite-vec 0.1.10 guarda el vector cuantizado además del completo, así que no ahorra disco (y está en alfa). Guardar int8 para el KNN y el float aparte para reordenar tampoco ahorra. Binario (`bit[384]`) pierde demasiado en el cruce de idiomas.

## Lo que pide antes de un plan

1. **Un brazo de `rag-eval --real --diff`** con los vectores de memorias cuantizados con la escala de arriba, contra la línea base de `config.yaml`, leyendo las filas por par de idiomas. Necesita el modelo real y el golden de `docs/eval/`, que está fuera de git: va en local. El umbral se fija antes de medir (por ejemplo, ningún caso de R@5 perdido en `es>en` y menos de 6 casos moviéndose en contra en total, la regla de `--diff`).
2. **El detector de contradicciones** medido con `conflict-eval` sobre los mismos vectores, porque sus umbrales son de distancia.
3. **El contrato de embedding**: el formato del vector entra en el contrato que fija `the_embedding_contract_is_pinned` (`crates/clawg-core/src/memory/embedding/embedder.rs:1685`), y una base con vectores float tiene que seguir abriéndose (la regla de `config.yaml` sobre datos guardados). La migración puede cuantizar el float guardado en SQL o en Rust, sin pasar el modelo.

## Fuera de alcance

- Cuantizar los pesos del modelo: es otra idea, pospuesta en `ideas.md:182`.
- Quitar el vector de las filas `superseded` (H7 de la investigación): queda con [knn-prefilter](../knn-prefilter/exploration.md) (37), que ya estudia esas filas en la ventana del KNN (su opción A las saca del corte) y midió con revision-recheck (70) que quitarles el vector no movió la calidad. Lo que ahorra en disco es poco frente a 147 y 148: un vector por revisión.
