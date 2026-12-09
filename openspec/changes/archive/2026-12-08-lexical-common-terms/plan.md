# lexical-common-terms — Plan

Corre en: local · Necesita a la persona: para aprobar el plan y para el juez de las búsquedas reales

## Problema

El canal léxico de memorias busca con un OR de los primeros 16 tokens de la pregunta, palabras funcionales incluidas. Se arma con `fts_match_expression` (`crates/clawg-core/src/memory/retrieval/search.rs:658-666`), los tokens salen de `fts_tokens` (`:671-675`) y el tope es `MAX_LEXICAL_TOKENS = 16` (`:638`). `bm25()` ordena y se queda con los 20 mejores (`LEXICAL_CANDIDATE_SQL`, `:705-721`). Desde memory-score-fusion (136), ese mismo `bm25` puede entrar al puntaje con el peso `bm25_weight` (`score.rs:117`, aplicado en `score.rs:281`), que hoy vale 0 (`score.rs:190`).

136 midió que un peso de 0,1 sube las memorias útiles en las búsquedas reales: el nDCG@10 pasa de 0,593 a 0,668 y 15 de 37 consultas sin nada útil pasan a traer algo. Pero quedó en 0, porque en el golden de 46 pierde 5 casos en recall@10, 4 de ellos `es>en` ([plan de 136](../2026-12-07-memory-score-fusion/plan.md), Verificación).

**Por qué se pierden.** Se revisaron las filas que entran al top 10 con 0,1 y desplazan a la esperada en esos 5 casos (`docs/eval/results/2026-12-07-real-msf-base.json` contra `…-sweep-bm25w0.10.json`, con el corpus de `docs/eval/golden.json`, 48 filas). Casi todo lo que comparten con la pregunta son palabras funcionales:

| Caso | Palabras que comparte la fila que entra, con la fracción de filas que las tienen |
|---|---|
| `es>en`, «¿Sobre qué framework está construido…» | `el` 31 %, `por` 15 %, `que` 15 %; `con` 25 %, `de` 31 %, `el` 31 %, `esta` 4 % |
| `es>en`, «¿Qué se entregó en la etapa…» | cinco filas, con `de` 31 %, `en` 21 %, `la` 17 %, `los` 15 %, `y` 19 %, `se` 6 %; una sola comparte una palabra de contenido (`contratos`, 2 %) |
| `en>en`, «What was delivered in the very first milestone…» | ocho filas, con `in` 23 %, `the` 21 %, `no` 23 %, `app` 17 %; dos comparten `was` o `first` |
| `es>en`, «El campo de país se pisaba…» | `al`, `del`, `el`, `que`, `un`, `de`, `se`; una comparte `exactamente` |
| `es>en`, «¿Cómo se ve la salida…» | `a` 25 %, `de` 31 %, `la` 17 % |

Es lo que la exploración de este cambio anticipaba: con el BM25 en el puntaje, el ruido de los términos comunes pesa («Orden respecto de memory-score-fusion», punto 2, en `exploration.md`). Si el canal deja de buscar por los términos que están en más del 10 % de las filas, esas filas no traen `bm25` por esas palabras, y el término de 136 deja de premiarlas.

search-real-queries (157) ya midió esta regla en las búsquedas reales: sólo los términos raros, de toda la consulta, traen una memoria útil que ni la búsqueda de hoy ni el canal de hoy traen en 84 consultas (24,5 %), y el `MATCH` tarda una mediana de 24 ms menos (`exploration.md`, «Medición con búsquedas reales»).

## Objetivo y fuera de alcance

Sirve al objetivo 1: encontrar mejor lo guardado. Cambia qué términos de la pregunta usa el canal léxico de memorias: los que están en más de una fracción fija de las filas del índice no generan candidatos. Después, con ese canal, se vuelve a medir el peso del BM25 de 136, que es lo que de verdad sube memorias.

Fuera de alcance:
- La búsqueda de docs (`search_project`). Usa la misma `fts_match_expression` (`project_docs/mod.rs:588`) y sigue igual: no hay un golden que mida su canal léxico (`exploration.md`, «Puerta de docs»).
- El bono de identificador: `identifier_matches` arma su propia expresión y no cambia.
- El buscador del visor (`viewer_match_expression`, `search.rs:682`).
- Una caché del df. Se lee en cada búsqueda; si el costo lo pide, es otro cambio.
- Separar por idioma el término de 136, la otra variante que dejó abierta. Se mide sólo si ésta no alcanza.

## Hecho

La regla, en una función pura sobre los tokens de la consulta, el df de cada uno y el número de filas del índice:

- H1. Dado un token que está en más de `ratio × filas` filas, cuando se arma la expresión, entonces MUST quedar fuera. → `search::tests::a_term_in_more_rows_than_the_ratio_is_left_out`
- H2. Dado un token que está en `ratio × filas` filas o menos, entonces MUST quedar. → `search::tests::a_term_at_the_ratio_stays`
- H3. Dado un token que está en una sola fila, entonces MUST quedar, aunque esa fila pase la fracción (índices chicos). → `search::tests::a_term_in_one_row_is_never_common`
- H4. Dado un token que `is_identifier` acepta (`search.rs:868-873`), entonces MUST quedar aunque pase la fracción. → `search::tests::an_identifier_is_never_common`
- H5. Dado un token sin df (el índice no lo tiene), entonces MUST quedar. → `search::tests::a_term_the_index_lacks_stays`
- H6. Dada una consulta cuyos tokens son todos comunes, entonces la expresión MUST ser la de hoy. → `search::tests::a_query_of_only_common_terms_keeps_todays_expression`
- H7. Dado un token raro después del puesto 16, entonces MUST entrar, y la expresión MUST tener a lo sumo 16 tokens. → `search::tests::a_rare_term_past_the_sixteenth_token_enters`
- H8. Dado `ratio = 1`, entonces la expresión MUST ser la de hoy, byte a byte. → `search::tests::a_ratio_of_one_keeps_todays_expression`

La lectura del df y el canal:

- H9. Dado un término con tildes y mayúsculas en la pregunta, cuando se lee su df, entonces MUST encontrar el término que el tokenizer de `memory_fts` indexó. → `search::tests::the_df_of_an_accented_query_term_is_found`
- H10. Dada una fila que comparte con la pregunta sólo palabras comunes y otra que comparte una rara, cuando el canal busca con el ratio puesto, entonces MUST proponer la segunda y no la primera. → `search::tests::a_row_sharing_only_common_terms_is_not_proposed`
- H11. Dado `ratio = 1`, entonces el canal MUST NOT leer el vocabulario del índice. → `search::tests::a_ratio_of_one_never_reads_the_vocabulary`
- H12. Si el df no se puede leer, el canal MUST buscar con la expresión de hoy. → `search::tests::an_unreadable_df_keeps_todays_expression` (la función pura, sin df) y `search::tests::an_unreadable_vocabulary_keeps_todays_candidates` (el canal, con la lectura rota)

La configuración y la evaluación:

- H13. `ScoringConfig::DEFAULT.common_term_ratio` MUST valer lo que decida la medición, y queda fijado. → `score::tests::scoring_config_default_pins_the_shipped_ranking_literals`
- H14. `rag-eval --sweep-common-ratio` MUST aceptar valores en (0, 1], repetidos, y cruzarse con los otros ejes. → tests de `cli.rs` y `build_grid` en `main.rs`

Lo que no cambia:
- `search_project`, `identifier_matches` y el visor: sus tests pasan sin tocarlos.
- Nada fuera de `search.rs`, `score.rs`, `eval_api.rs`, `rag-eval` y las specs `retrieval` y `eval`.
- No se afloja ni se borra ningún test existente.

## Medición

Con el modelo real, el build de debug de `target-test` y una corrida por vez (la fase real de 136 se cortó por falta de memoria del sistema). La base se corre de nuevo en el commit de partida: el decaimiento lee el reloj.

Los dos ejes se miden con un solo valor de la fracción, **10 %**, fijado antes de medir: es el de la lectura exploratoria (`exploration.md`, «Puerta de medición») y el que midió 157. No se barre la fracción.

**Etapa A, el canal solo** (`ratio = 0,10`, `bm25_weight = 0`). Golden de 46, golden ampliado y `golden-cross.json` (48 casos, en las dos direcciones), en corrida normal y en `--agent-view`.

| # | Métrica | Umbral |
|---|---|---|
| A1 | Golden de 46, `--diff` de recall@5 y de `search.found` | más casos mejores o iguales que peores, a lo sumo 2 peores y ninguna primaria `regressed` |
| A2 | Ampliado: R@5 de `natural`, `multi_ref`, `high_importance`, `low_importance` y `long` | no baja en ningún subconjunto |
| A3 | Filas de par de idioma de `--diff` en el golden de 46 y en `golden-cross` | ninguna pierde un caso |
| A4 | `--lexical-only --diff` en el ampliado | mejoran al menos 6 y empeoran a lo sumo 1 |
| A5 | Tokens medios de `search_memory` y de `recall_context` en el golden de 46 | no suben |
| A6 | Latencia p99 de `--agent-view` en el golden de 46 | a lo sumo +20 % |

**Etapa B, el canal más el peso de 136** (`ratio = 0,10`, `bm25_weight` en 0,1, 0,2 y 0,3). Los umbrales de 136, sin cambiar ninguno: U1 a U4, U6 y U7 de su plan (`lexical_related` no baja de la base; `lexical` 30/30; el golden de 46 con a lo sumo 2 peores; ningún subconjunto del ampliado baja; tokens a lo sumo +10 %; latencia a lo sumo +20 %), más A3.

**Búsquedas reales**, con la tubería de 157 y 136 (`docs/eval/real-queries/`, fuera de git): una copia nueva del snapshot `pre-migration` de prod en un home temporal, el daemon de `target-test`, `--profile dev` y `--port 0`. Prod no se abre. El juez (Sonnet, `judge.md`, a ciegas) califica sólo los pares que todavía no tienen nota. Se corren la base, la etapa A y el peso de B que pase los sintéticos; si no pasa ninguno, sólo A.

| # | Métrica | Umbral |
|---|---|---|
| R1 | Consultas cuyo resultado visible tiene una memoria con nota 2 | al menos 6 netas más mejores que peores, p < 0,05 |
| R2 | nDCG@10 medio | no baja |
| R3 | Filas y caracteres visibles por consulta | a lo sumo +10 % |

**Regla de decisión:**
1. Si un peso de B cumple todos sus umbrales y R1 a R3: `common_term_ratio = 0,10` y el menor peso que cumple.
2. Si no, y A cumple A1 a A6 y R2 y R3 (R1 no se le pide: sin el peso, el canal casi no mueve lo visible): `common_term_ratio = 0,10` y el peso sigue en 0.
3. Si no: los dos quedan apagados (`ratio = 1`, peso 0), y se decide si el código queda o se revierte.

Un umbral que falla se anota tal cual y no se mueve.

## Decisión

**Qué tokens entran: los raros de toda la consulta, hasta 16.** La exploración recomendaba mirar sólo los 16 primeros, para cambiar una cosa por vez (D4). Se elige la forma que midió 157, porque es la única con una medición real detrás: 196 de las 343 búsquedas reales pasan de 16 tokens, y la palabra que nombra la cosa suele estar al final. Lo que cuesta: el df se lee de todos los tokens, no de 16.

**Sin piso de filas; un término en una sola fila nunca es común.** La exploración proponía que con menos de 200 filas la regla no actúe (D3). Con ese piso la regla no actúa en el golden de 46 ni en el de cruce, que tienen 48 filas, y es justo ahí donde 136 perdía casos. Además, en esas 48 filas la regla ya separa bien: deja fuera `de`, `el`, `the`, `in` y deja `contratos`, `exactamente`. El riesgo de un índice muy chico lo acota H3. La alternativa, un piso y medir el golden de 46 con el piso bajado sólo para la evaluación, mediría algo que el producto no hace.

**La fracción vive en `ScoringConfig`, con 1 como apagado.** Así se barre con `rag-eval`, como `bm25_weight`, sin un build por valor, salvo `--agent-view` y las búsquedas reales, que usan el valor por defecto del daemon. La alternativa, una constante, obliga a un build por cada punto de la medición.

**El df sale de `fts5vocab`**, de la tabla temporal que ya crea el ancla (`store/bm25_anchor.rs:36`), con una consulta por término. El término se pliega como el tokenizer `unicode61 remove_diacritics 2`: minúsculas y sin marcas diacríticas, con `unicode-normalization`, que el crate ya usa (`crates/clawg-core/Cargo.toml:49`). Un pliegue que falla da df 0 y el término queda, que es el comportamiento de hoy (H5).

**Añadido el 2026-12-08, después de medir: lo común se mide contra las filas del idioma de la consulta.** Con el umbral contra todas las filas, en `golden-cross` (48 filas, 22 en español) las filas que siguen desplazando a la esperada comparten con la pregunta `se`, `un`, `is` o `s`: están en 3 o 4 de las 48 filas (menos del 10 %), pero en el 14 % de las de su idioma. Ahora `N` son las filas vivas de `memory` en el idioma que `language::detect` da para la consulta (`memory.lang`, V22), y todas las del índice si no hay idioma o no hay filas en él. El df sigue siendo el de todo el índice, porque contarlo por idioma pide un `MATCH` con join por término. Lo que cuesta: un `count` más por búsqueda, y una consulta en el idioma con pocas filas deja fuera más términos. Se mide con los mismos umbrales, de cero.

- H15. Dada una consulta con idioma y filas en ese idioma, entonces `N` MUST ser esas filas. → `search::tests::a_term_is_measured_against_the_rows_in_the_query_language`
- H16. Sin idioma de la consulta, o sin filas en él, `N` MUST ser todas las filas del índice. → `search::tests::without_a_query_language_a_term_is_measured_against_every_row`, `search::tests::without_rows_in_the_query_language_a_term_is_measured_against_every_row`
- H17. Dada una palabra que está en menos del 10 % de todas las filas y en más del 10 % de las del idioma de la consulta, entonces el canal MUST NOT buscar por ella. → `search::tests::a_word_common_only_in_the_query_language_proposes_nothing`
- H18. Las filas de un idioma MUST NOT contar las borradas. → `fts_vocabulary::tests::the_rows_in_a_language_leave_out_the_deleted_ones`

**Añadido el 2026-12-08, después de medir: las piezas de un nombre con guion o punto nunca son comunes.** `fts_tokens` parte `scarlet-heron` en `scarlet` y `heron`; en el ampliado cada pieza está en muchas filas, el umbral las dejaba fuera y `--lexical-only` perdía la fila que las nombra (A4: 10 mejores y 14 peores, casi todas con un nombre así). En un store real pasa con `claw-garden` o `memory-score-fusion`. Un trozo de la consulta hecho de letras, dígitos y `_` unidos por `-` o `.` en dos partes o más es un nombre, y sus tokens no se clasifican (`name_pieces`). Lo que cuesta: un punto entre dos palabras sin espacio también cuenta como nombre.

- H19. Dado un nombre con guion cuyas piezas son comunes, entonces el canal MUST buscar por sus piezas. → `search::tests::the_pieces_of_a_hyphenated_name_are_never_common`
- H20. Lo mismo con un nombre con punto. → `search::tests::the_pieces_of_a_dotted_name_are_never_common`
- H21. La misma palabra fuera de un nombre MUST seguir pudiendo ser común. → `search::tests::a_word_out_of_a_name_can_still_be_common`

**Añadido el 2026-12-08, en el cierre: el término BM25 no suma bajo el piso de coseno.** Con el peso encendido, una fila que el embedder pone bajo el piso (`cos' = 0`) sumaba `w × bm25'` y salía con score mayor que 0. En un store chico, donde ningún término es común, o con una consulta de sólo términos comunes, que vuelve a la expresión de siempre, una fila que comparte con la pregunta sólo `the` se mostraba en vez de decir que no hay nada relevante (`search_memory_tells_nothing_relevant_from_nothing_stored`). Elegido: el término sólo suma cuando `cos' > 0`, así reordena lo que el embedder ya encuentra relacionado y la abstención es la de antes del término. Descartado: aceptar el comportamiento y cambiar el test, porque muestra memorias que no sirven justo cuando no hay nada que mostrar; y no dar `bm25'` cuando todos los términos son comunes, porque no arregla el store chico. Lo que cuesta: una fila que sólo trae el canal léxico y queda bajo el piso ya no sube por sus palabras.

- H22. Dada una fila con `cos' = 0` y `bm25' = 1`, entonces su score MUST ser 0 con cualquier peso. → `score::tests::a_row_below_the_cosine_floor_gets_no_bm25_term`

## Pasos

1. Tests H1 a H8 → la función pura que elige los tokens. Commit.
2. Tests H9 a H12 → la lectura del df y su uso en `lexical_candidates` (`search.rs:800-842`), con la fracción en `ScoringConfig` y apagada (`ratio = 1`). La spec `retrieval` cambia en el mismo commit. Commit.
3. Test H14 → `EvalScoringConfig.common_term_ratio` (`eval_api.rs:143-200`) y `--sweep-common-ratio` en `rag-eval` (`cli.rs:58`, `build_grid` en `main.rs:1310`), con el molde de `--sweep-bm25-weight`. La spec `eval` cambia en el mismo commit. Commit.
4. Medir la base, la etapa A y la etapa B en los sintéticos. Sin commit: va a `Registro`.
5. Búsquedas reales y juez. Cada valor por defecto que hace falta es un build de `target-test` con el valor cambiado sin commitear, y se restaura al terminar. Sin commit: va a `Registro`.
6. Fijar el valor por defecto según la regla de decisión. Test H13. Commit.
7. Cierre: la suite y los dos clippy. Revisión con `clawg review` y `change-reviewer` en paralelo. Verificación, archivo y versión.

## Registro

- 2026-12-08: reabierto desde el archivo para probar si el canal sin términos comunes deja usar el peso del BM25 de 136. La razón está en «Problema»: las filas que desplazaban a las esperadas en el golden de 46 compartían sobre todo palabras funcionales.
- 2026-12-08: la persona aprobó el plan. La aprobación incluye copiar otra vez el snapshot `pre-migration` de prod a un home temporal (prod no se abre) y gastar en el juez.
- 2026-12-08: los pasos 1 y 2 van en un solo commit. La función que elige los términos no tiene otro uso hasta que el canal la llama, y un build sin tests da `dead_code`, que en este repositorio es un error.
- 2026-12-08: la lectura del número de filas y del df quedó en un módulo propio, `store/fts_vocabulary.rs`, que también usa el ancla de 136 (`store/bm25_anchor.rs`). El plan no lo nombraba entre los archivos que cambian. Va en `store/` porque sólo depende de SQLite, como el ancla.
- 2026-12-08: dos tests que el plan no listaba: `at_most_sixteen_rare_terms_enter` (H7 tenía dos afirmaciones) y `a_repeated_rare_term_enters_once`. Un término raro repetido entra una vez, porque FTS5 suma el bm25 de cada frase del OR y un repetido contaría doble. `the_terms_whose_df_is_read_are_the_folded_non_identifiers_once_each` prueba qué términos se leen.
- 2026-12-08: `rag-eval --lexical-only` pasa por `lexical_channel_only`, que ahora recibe el umbral. Hasta el paso 3 le llega el valor por defecto.
- 2026-12-08: pasos 1 y 2 en `f6231e5b`.
- 2026-12-08: `--sweep-common-ratio` es el único barrido que acepta `--lexical-only`, porque cambia el canal que ese brazo mide (A4 lo necesita). Cada valor escribe su propio archivo, con el tag `lexical-only_common<r>`.
- 2026-12-08: paso 3 en `373437ca`.
- 2026-12-08: medición sintética (paso 4) en `373437ca`, con el modelo real y el build de debug de `target-test`; resultados en `docs/eval/results/2026-12-08-real-lct-*.json` (fuera de git). La base es ese commit con los valores por defecto (umbral 1, peso 0).
  - **Etapa A (umbral 0,10, peso 0):** ningún caso se mueve en el golden de 46, el ampliado ni `golden-cross`, en ninguna métrica: los candidatos que cambian se puntúan por coseno y no llegan arriba. A1, A2 y A3 se cumplen. **A4 falla:** `--lexical-only --diff` en el ampliado da recall@5 8 mejores y 13 peores (`en>en` pierde 4); la regla pedía al menos 6 y a lo sumo 1.
  - **Etapa B (umbral 0,10 con peso 0,1):** golden de 46, recall@5 3 mejores y 0 peores, recall@10 0 y 1 (`en>en`); ampliado, recall@5 21 y 3, ningún subconjunto baja y `lexical_related` sube de 0,742 a 0,933; `golden-cross`, recall@5 0 y 2 (un `en>es`, un `es>en`) y recall@10 0 y 2 (`es>en`). **A3 falla:** una fila de par pierde casos en el golden de 46 y en `golden-cross`. Con 0,2 y 0,3 las pérdidas crecen (cross 0,2: recall@5 1 y 6).
  - Referencia, fuera de la regla: el peso 0,1 de 136 sin este cambio, sobre la misma base, pierde en `golden-cross` 6 casos en recall@5 y 4 en recall@10, todos `es>en` salvo uno; en el golden de 46 perdía 5 en recall@10. Sacar los términos comunes reduce esas pérdidas a la mitad o menos, pero no las elimina.
  - Por la regla de decisión, ni A ni B se pueden elegir con los sintéticos. Ni la vista del agente ni las búsquedas reales se corrieron todavía.
- 2026-12-08: con los sintéticos fuera de la regla, la persona pidió medir igual la vista del agente y las búsquedas reales de B con peso 0,1, para tener el dato completo, y ver caso por caso qué mejora y qué empeora antes de decidir.
- 2026-12-08: paso 5. Dos builds de `target-test` con los valores por defecto cambiados sin commitear (base: umbral 1 y peso 0; B: umbral 0,10 y peso 0,1), restaurados con `git checkout` al terminar cada uno. Búsquedas reales sobre una copia nueva del snapshot `pre-migration` por corrida (`docs/eval/real-queries/real-lct-*.jsonl`). El juez (Sonnet, `judge.md`, a ciegas) calificó en 9 tandas los 223 pares sin nota (`new_pool3.py`, `batches3/`, `qrels2/lct-*.jsonl`); ninguno quedó sin nota.
- 2026-12-08: resultado de la primera medición completa de B (umbral 0,10 contra todas las filas, peso 0,1). Búsquedas reales: lo visible con una memoria útil pasa de 303 a 310 de 343 (10 mejores y 3 peores, p = 0,09: **R1 no**); nDCG@10 de 0,589 a 0,678 (R2 sí); filas visibles +0,1 % y caracteres +0,6 % (R3 sí); de 36 consultas sin nada útil en el top 10 rescata 13. Vista del agente en el golden de 46: tokens de `search_memory` −3,1 % y de `recall_context` +5,2 % (U6 sí); `search.found` 1 mejor y 2 peores (**U3 no**: pide más mejores o iguales que peores); latencia p99 −44 % y −31 % (U7 sí). En el ampliado, `lexical_related` todas a la vista de 0,70 a 0,93 (U1 sí) y `search.found` 5 y 1; `lexical` 30/30 con R@5 y MRR en 1 (U2 sí). Fallan U3, A3 y R1.
- 2026-12-08: la persona eligió no apagarlo sino arreglar la pérdida que queda, contando lo común contra las filas del idioma de la consulta (ver «Decisión»), y medirlo completo con los mismos umbrales. También eligió abrir lexical-stemming (139) después de cerrar este cambio, medido sobre él. docs-query-language (135) no entra: cambia `search_project`, no la búsqueda de memorias.
- 2026-12-08: la regla por idioma en `73e8d6bb`. Medición sintética de cero, en ese commit (`docs/eval/results/2026-12-08-real-lct2-*.json`). Con peso 0 sigue sin moverse ningún caso. Con umbral 0,10 y peso 0,1, contra la base del mismo momento:
  - Golden de 46: recall@1 3 mejores y 1 peor (`es>en`), recall@5 3 y 0, recall@10 0 y 1 (`en>en`, el mismo caso que antes).
  - `golden-cross`: recall@5 y recall@10 sin cambios (antes 2 peores en cada uno); recall@1 4 peores (antes 5), MRR de 0,713 a 0,672 (antes 0,643).
  - Ampliado: recall@5 22 y 2, recall@10 15 y 1; ningún subconjunto baja; `lexical_related` de 0,742 a 0,933.
  - `--lexical-only` en el ampliado: 10 mejores y 14 peores (A4 sigue sin cumplirse).
  - Con 0,2 y 0,3 vuelven las pérdidas en `golden-cross` (recall@5 2 peores, recall@1 6 y 12).
- 2026-12-08: vista del agente y búsquedas reales de la regla por idioma (umbral 0,10, peso 0,1), con una base nueva en `73e8d6bb` (`real-lct2-*.jsonl`); el juez calificó en 4 tandas los 87 pares nuevos (`new_pool4.py`, `batches4/`, `qrels2/lct2-*.jsonl`), ninguno sin nota. Contra esa base:
  - Búsquedas reales: lo visible con una memoria útil pasa de 302 a 311 de 343, 12 mejores y 3 peores, p = 0,035 (**R1 sí**); nDCG@10 de 0,587 a 0,672 (R2 sí); filas +0,0 % y caracteres +0,4 % (R3 sí); de 36 consultas sin nada útil en el top 10 rescata 13. La versión anterior, contra la misma base, da 11 y 3 (p = 0,057).
  - Vista del agente, golden de 46: tokens de `search_memory` −5,3 % y de `recall_context` +3,3 % (U6 sí); `search.found` 1 mejor y 2 peores (**U3 no**); latencia p99 +14 % y −2 % (U7 sí). Ampliado: `lexical_related` todas a la vista de 0,70 a 0,93 (U1 sí).
  - Siguen sin cumplirse U3, A3 (en `golden-cross` recall@1 pierde 4 casos, 2 `es>en` y 2 `en>es`, sin pérdidas en recall@5 ni recall@10; en el golden de 46 recall@10 pierde el caso `en>en` de siempre) y A4 (`--lexical-only` 10 y 14).
- 2026-12-08: la persona eligió activarlo, pero antes proteger los nombres con guion y volver a medir (ver «Decisión»).
- 2026-12-08: la protección de los nombres en `78f1a355`. Medición sintética de cero en ese commit (`lct3-*`): ningún número cambia respecto de la regla por idioma, ni en el golden de 46, ni en `golden-cross`, ni en el ampliado, ni en `--lexical-only` (sigue en 10 y 14). El diagnóstico de A4 estaba mal: en «who runs scarlet-heron, how do people get in, and what does it report», `scarlet` y `heron` están en 53 y 46 de 1.280 filas, por debajo del umbral (65,7 con las 657 filas en inglés), y nunca se dejaron fuera. Lo que se deja fuera son `in`, `and` e `it` (223, 286 y 171 filas), que en ese corpus plantillado separan a la fila esperada de las otras que nombran `scarlet-heron`. Es el costo de sacar las palabras funcionales del canal solo, y en la búsqueda completa no se ve (el ampliado gana 22 casos y pierde 2 en recall@5). La protección de los nombres queda, porque en un store real piezas como `memory` o `garden` sí pasan el umbral, pero ninguna medición de este cambio la pone a prueba.
- 2026-12-08: búsquedas reales de la protección de los nombres, con su base (`real-lct3-*`); el juez calificó en 2 tandas los 39 pares nuevos (`new_pool5.py`, `batches5/`, `qrels2/lct3-*.jsonl`), ninguno sin nota. Contra esa base: 10 mejores y 2 peores, p = 0,039 (R1 sí); nDCG@10 de 0,585 a 0,670; filas +0,0 % y caracteres +0,2 %. Vista del agente en el golden de 46: tokens de `search_memory` −5,3 % y de `recall_context` +4,1 %; `search.found` igual que con la regla por idioma. Entre una base y otra el decaimiento mueve el top 10 de muchas consultas, así que la protección de los nombres no se puede separar del ruido en las búsquedas reales; en los sintéticos no mueve nada.
- 2026-12-08: paso 6. Por decisión de la persona, con todos los resultados a la vista, `bm25_weight = 0,1` y `common_term_ratio = 0,10` quedan por defecto, aunque la regla de decisión escrita antes de medir no lo permitía. Quedan sin cumplirse, y la persona los aceptó:
  - U3: en el golden de 46, `search.found` 1 mejor y 2 peores.
  - A3: en `golden-cross`, recall@1 pierde 4 casos (2 `es>en` y 2 `en>es`), sin pérdidas en recall@5 ni recall@10; en el golden de 46, recall@10 pierde el caso `en>en` «What was delivered in the very first milestone…».
  - A4: `--lexical-only` en el ampliado, 10 mejores y 14 peores.
  Los motivos: en las búsquedas reales la mejora pasa R1 (p < 0,05) en dos mediciones, el nDCG@10 sube un 14 %, los tokens de `search_memory` bajan, y las pérdidas que quedan son chicas y en su mayoría no son del cruce de idiomas.
- 2026-12-08: con los valores por defecto nuevos, nueve tests que usaban `ScoringConfig::DEFAULT` como si el peso fuera 0 fallaron. Los de `score.rs` aíslan la importancia o reconstruyen el puntaje: el hit neutro lleva ahora `bm25_norm = 1` y la reconstrucción suma el término. Los tres de `search.rs` que comparan contra el peso 0 lo piden explícito (`with_bm25_weight(0.0)`). Ninguno se aflojó: cada uno sigue comprobando lo mismo.
- 2026-12-08: cierre en `65bce8dc`. La primera corrida de la suite la cortó el sistema por falta de memoria, sin resultados; la segunda, con `CARGO_BUILD_JOBS=4`, pasó los dos clippy y falló en `mcp::server::tests::search_memory_tells_nothing_relevant_from_nothing_stored`. Con una sola memoria («the release branch is cut on thursdays») y la pregunta «which port does the proxy use», comparten sólo `the`; en un índice de una fila ningún término es común, el `bm25'` de esa fila suma 0,05 y la búsqueda la muestra en vez de decir que no hay nada relevante. Lo mismo pasa en cualquier store cuando todos los términos de la consulta son comunes y el canal vuelve a la expresión de siempre. Es un defecto del término de 136 encendido, no del test.
- 2026-12-08: la persona aprobó el arreglo: el término BM25 sólo suma cuando el coseno re-escalado es mayor que 0 (`score.rs`), así que una fila que el embedder pone bajo el piso sigue en 0 y la abstención es la de antes. Test nuevo `a_row_below_the_cosine_floor_gets_no_bm25_term`, que falla sin el arreglo. Cambia el ranking, así que se mide todo de nuevo con los mismos umbrales.
- 2026-12-08: cierre en `0fb5e6dd`, con `CARGO_BUILD_JOBS=4` y `--no-fail-fast`: los dos clippy pasan, y de la suite sólo falla `conventions::the_memory_modules_cycle_only_where_listed`. `search.rs` usa ahora `language::detect`, y `language.rs` ya usaba los predicados de alcance de `search.rs` para contar los saves de un idioma: es un círculo nuevo. Se suma `retrieval/language` al círculo de `retrieval` en `tests/conventions.rs`, con su motivo.
- 2026-12-08: medición completa con el arreglo del piso (`lct4-*`, `real-lct4-*`; el juez calificó en 1 tanda los 9 pares nuevos, `new_pool6.py`, `qrels2/lct4-00.jsonl`). Como los valores por defecto ya son los nuevos, la base se pide explícita (`--sweep-bm25-weight 0 --sweep-common-ratio 1`, y un build con peso 0 y umbral 1 para la vista del agente y las búsquedas reales). Contra la base del mismo momento:
  - Golden de 46: recall@1 3 mejores y 1 peor, recall@5 3 y 0, **recall@10 sin pérdidas** (antes perdía el caso `en>en`).
  - `golden-cross`: recall@5 y recall@10 sin cambios; recall@1 3 peores (antes 4); MRR de 0,713 a 0,683.
  - Ampliado: igual que antes del arreglo (recall@5 22 y 2, recall@10 15 y 1, ningún subconjunto baja, `lexical_related` de 0,742 a 0,933); `--lexical-only` 10 y 14.
  - Vista del agente, golden de 46: tokens de `search_memory` −7,4 % y de `recall_context` +0,9 %; latencia p99 −8 % y −19 %; `search.found` 1 mejor y 2 peores. Ampliado: `lexical_related` todas a la vista de 0,70 a 0,93.
  - Búsquedas reales: 10 mejores y 3 peores, p = 0,092 (R1 no en esta corrida; las dos anteriores dieron 0,035 y 0,039 con 12/3 y 10/2); nDCG@10 de 0,582 a 0,670; filas y caracteres sin cambio; de 36 consultas sin nada útil en el top 10 rescata 11. Ninguna consulta queda sin nada visible, ni en la base ni con el cambio.
  - Siguen sin cumplirse U3, A3 (recall@1 de `golden-cross` y uno `es>en` en recall@1 del golden de 46) y A4; R1 queda en el borde según la corrida.
- 2026-12-08: la persona vio la medición con el arreglo del piso, con R1 sin cumplir en esa corrida (p = 0,092), y dijo: «Si, ya con esta version podemos hacer el cierre». Los valores por defecto quedan en `bm25_weight = 0,1` y `common_term_ratio = 0,10` con esa medición. Sin cumplir en ella: U3 (`search.found` 1 mejor y 2 peores en el golden de 46), A3 (recall@1 de `golden-cross` pierde 3 casos y recall@1 del golden de 46 uno `es>en`), A4 (`--lexical-only` 10 y 14) y R1. U2 se cumple: `lexical` 30 de 30 con recall@5 y MRR en 1.
- 2026-12-08: primera ronda de revisión sobre `f5af911c..7e1e8d60`. `change-reviewer` y `clawg review` (Cursor; `gemini-4-carbon-high` llegó al límite de uso y la corrió `grok-4.7-high`, sesión `40a82526`) dieron WARNINGS los dos, con todos los criterios cumplidos. Cada hallazgo se comprobó en el código:
  - Los dos: el Registro no anotaba que la persona aceptara la medición final, con R1 sin cumplir. Línea de arriba.
  - Los dos: la rama de error del canal (H12) no tenía test, sólo la función pura. Test nuevo `an_unreadable_vocabulary_keeps_todays_candidates`: una tabla temporal con el nombre del vocabulario y sin sus columnas hace fallar la lectura del df, y el canal con 0,10 propone lo mismo que con 1. Falla si la rama de error devuelve otra cosa.
  - Los dos: el motivo del círculo en `tests/conventions.rs` mezclaba dos cuentas (las filas del idioma no se cuentan con los predicados de alcance). Reescrito: el canal usa `language::detect`, y `count_saves_in` usa los predicados de `search.rs`.
  - Los dos: la spec `eval` citaba `search.rs:785` para `lexical_candidates`. Sin número de línea ahora.
  - `change-reviewer`: el arreglo del piso no estaba en «Decisión» ni tenía H. Entrada nueva y H22.
  - `change-reviewer`: `full_score_expression_in_sql_integration` reconstruía el puntaje sin la condición del piso. Ahora la repite.
  - `change-reviewer`: el enlace de la spec `retrieval` al plan se rompe al archivar. Se reescribe al archivar.
  - Sin cambio: `clawg review` señala que `e32b75b8` y `7e1e8d60` nombran el cambio en el mensaje. Corregirlo reescribe el historial, que no se hace sin pedido, y los commits de openspec nombran su cambio en todo el historial (por ejemplo `5858e633`). `change-reviewer` señala que entre `73e8d6bb` y `6b924132` hay commits con un test de la suite en rojo; la regla pide los tests de los archivos de cada commit, y se cumplió.
- 2026-12-08: segunda ronda sobre `7e1e8d60..528c3e20`, sólo lo que cambió: `change-reviewer` y `clawg review` (`grok-4.7-high`, sesión `6d8f6a98`) dieron CLEAN los dos. Queda una sugerencia de `clawg review` sin tomar: `full_score_expression_in_sql_integration` repite la condición del piso con un hit sobre el piso, así que no la ejercita; la fija H22. El enlace de la spec `retrieval` al plan se reescribió al archivar.
- 2026-12-08: archivado.

## Verificación

Medido el 2026-12-08 con el modelo real y el build de debug de `target-test`, cada versión contra una base corrida en el mismo momento (el decaimiento lee el reloj). La versión que sale es la de `0fb5e6dd`: umbral 0,10 contra las filas del idioma de la consulta, nombres protegidos, peso 0,1 y el término sólo sobre el piso. Sus números, contra la base con peso 0 y umbral 1 (`lct4-*`):

**Sintéticos.**

| # | Umbral | Resultado |
|---|---|---|
| A1 / U3 | golden de 46: recall@5 y `search.found` con más mejores o iguales que peores, a lo sumo 2 peores | recall@5 3 y 0; `search.found` 1 y 2: **no** |
| A2 / U4 | R@5 de cada subconjunto del ampliado no baja | cumple: `natural` 0,435 → 0,500, `multi_ref` 0,653 → 0,722, `low_importance` 0,917 → 1,000 |
| A3 | ninguna fila de par pierde un caso | recall@5 y recall@10 sin pérdidas en el golden de 46 ni en `golden-cross`; recall@1 pierde 3 en `golden-cross` y 1 `es>en` en el golden de 46: **no** |
| A4 | `--lexical-only` en el ampliado: al menos 6 mejores y a lo sumo 1 peor | 10 y 14: **no** |
| U1 | `lexical_related` todas a la vista no baja de 0,70 | 0,70 → 0,93 |
| U2 | `lexical` 30/30, R@5 ≥ 0,90, MRR ≥ 0,80 | 30/30, R@5 y MRR en 1 |
| U6 | tokens a lo sumo +10 % | `search_memory` −7,4 %, `recall_context` +0,9 % |
| U7 | latencia p99 a lo sumo +20 % | −8 % y −19 % |

En el golden de 46, recall@10 queda igual que la base (antes del piso perdía un caso `en>en`). En `golden-cross` el MRR baja de 0,713 a 0,683.

**Búsquedas reales** (343 consultas, juez Sonnet a ciegas; 358 pares nuevos calificados en el cambio, ninguno sin nota).

| # | Umbral | Resultado |
|---|---|---|
| R1 | lo visible trae una memoria útil: al menos 6 netas y p < 0,05 | 303 → 310, 10 mejores y 3 peores, p = 0,092: **no** (las dos versiones de antes del piso dieron p = 0,035 y 0,039) |
| R2 | nDCG@10 no baja | 0,582 → 0,670 |
| R3 | filas y caracteres visibles a lo sumo +10 % | sin cambio |

De las 36 consultas cuyo top 10 de la base no trae nada útil, el cambio rescata 11. Ninguna consulta queda sin nada visible.

**Decisión.** Por la regla escrita antes de medir, los dos valores tendrían que quedar apagados. La persona los dejó encendidos con todos los resultados a la vista (Registro), aceptando U3, A3, A4 y R1 sin cumplir.

**Cierre.** En `528c3e20`, en Windows con `--target-dir target-test` y `CARGO_BUILD_JOBS=4`: `cargo test --locked --workspace --no-fail-fast` pasa, y `cargo clippy --locked --workspace --all-targets -- -D warnings` y `cargo clippy --locked -p clawg-cli -- -D warnings` no dan nada. Una corrida anterior la cortó el sistema por falta de memoria, y otra encontró el test de abstención y el círculo de módulos (Registro).

**Revisión.** Dos rondas con `change-reviewer` y `clawg review`: WARNINGS los dos en la primera, con cada hallazgo resuelto o explicado en el Registro, y CLEAN los dos en la segunda.

**Pendiente en local.** Nada que pida otra corrida. Los datos de la medición (`docs/eval/results/2026-12-08-real-lct*`, `docs/eval/real-queries/real-lct*`, `qrels2/lct*`) quedan fuera de git. lexical-stemming (139) se mide sobre esta versión.
