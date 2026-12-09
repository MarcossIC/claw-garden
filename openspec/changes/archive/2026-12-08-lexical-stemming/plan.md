# lexical-stemming — Plan

Corre en: local · Necesita a la persona: para aprobar el plan y para el juez de las búsquedas reales

## Problema

El canal léxico de memorias busca formas exactas. `lexical_match_expression` (`crates/clawg-core/src/memory/retrieval/search.rs:685-711`) arma un OR de los términos raros de la consulta, cada uno entre comillas, sin raíz ni prefijo; los tokens salen de `fts_tokens` (`:762-766`) y se pliegan como el tokenizer `unicode61 remove_diacritics 2` en `fold_term` (`:755-757`). Una consulta con «decidió» no trae una fila con «decidido», ni «deployed» una con «deployment».

Desde 0.109.0 ese canal pesa en el puntaje: el `bm25` de cada candidato entra con `bm25_weight = 0,1` (`score.rs:199`) cuando el coseno re-escalado es mayor que 0, y los términos comunes quedan fuera con `common_term_ratio = 0,1` (`score.rs:200`). La exploración pedía justo esto antes de medir 139: con el canal sin peso, un mejor recall léxico se mediría como cero (`exploration.md`, «Orden con memory-score-fusion»).

search-real-queries (157) ya simuló la idea sobre las 343 búsquedas reales: las raíces de español y de inglés de los 16 primeros tokens, buscadas como prefijo (`bm25_raiz`, `docs/eval/real-queries/arms.py:80-86`), traen una memoria útil que ni la búsqueda de entonces ni el canal de entonces traían en 88 consultas (25,7 %). Es una cota superior: dice que hay algo que ganar, no que el cambio lo gane sin romper otra cosa.

## Objetivo y fuera de alcance

Sirve al objetivo 1: encontrar mejor lo guardado. A cada término raro de la consulta se le suman sus raíces en español y en inglés, buscadas como prefijo, sin tocar el índice. Es el enfoque C de la exploración, el único que se puede medir y descartar sin migración: si no mejora, se revierte con el código.

Fuera de alcance:
- Una columna de raíces en `memory_fts` o un tokenizer propio (enfoques A y B): piden migración. Se abren sólo si C mide bien y deja algo claro sin cubrir.
- La búsqueda de docs (`search_project`): usa `fts_match_expression` (`project_docs/mod.rs`) y sigue igual.
- `identifier_matches` y el bono de identificador, y el buscador del visor (`viewer_match_expression`, `search.rs:773`).
- Elegir el stemmer por el idioma de la consulta: se aplican los dos a cada término, como en la simulación. Si la medición muestra falsos amigos entre idiomas, es la primera variante a probar.
- Cambiar `bm25_weight` o `common_term_ratio`.

## Hecho

La expresión, en una función pura:

- H1. Con `stem_terms` apagado, la expresión MUST ser la de hoy, byte a byte, en las tres ramas (términos raros, todos comunes, df ilegible). → `search::tests::without_stems_the_expression_is_todays`
- H2. Dado un término raro con una raíz distinta de él y de 3 caracteres o más, la expresión MUST llevar el término exacto y la raíz como prefijo (`"deployed" OR "deploy"*`). → `search::tests::a_rare_term_brings_its_stem_as_a_prefix`
- H3. La raíz española MUST salir de la palabra con sus tildes y plegarse después: «decidió» da `"decid"*`, no `"decidi"*`. → `search::tests::a_spanish_stem_is_taken_before_folding`
- H4. Dadas una raíz española y una inglesa iguales, MUST entrar una vez. → `search::tests::a_stem_shared_by_both_languages_enters_once`
- H5. Un identificador (`is_identifier`, `search.rs:982`) MUST NOT llevar raíz. → `search::tests::an_identifier_brings_no_stem`
- H6. Una pieza de un nombre con guion o punto (`name_pieces`, `search.rs:734`) MUST NOT llevar raíz. → `search::tests::a_name_piece_brings_no_stem`
- H7. Una raíz de menos de 3 caracteres MUST NOT entrar. → `search::tests::a_stem_under_three_characters_stays_out`
- H8. Una raíz cuyo prefijo está en más filas que el umbral de términos comunes MUST quedar fuera, y su término exacto MUST quedar. → `search::tests::a_common_stem_prefix_stays_out_and_its_term_stays`
- H9. Con una consulta de sólo términos comunes, la expresión MUST ser la de hoy, sin raíces. → `search::tests::a_query_of_only_common_terms_brings_no_stems`

El vocabulario y el canal:

- H10. Las filas de un prefijo MUST salir de `fts5vocab` como la suma de las filas de cada término que empieza con él (una cota superior: una fila con dos formas cuenta dos veces). → `fts_vocabulary::tests::the_rows_of_a_prefix_add_up_its_terms`
- H11. Dada una fila con «decisión» y la consulta «decisiones», con `stem_terms` el canal MUST proponerla, y sin él MUST NOT. → `search::tests::a_row_with_another_inflection_is_proposed_with_stems`
- H12. Dadas una fila con la forma exacta y otra sólo con una inflexión, con `stem_terms` la exacta MUST ir primero por bm25. → `search::tests::the_exact_form_outranks_an_inflection`
- H13. Con `common_term_ratio = 1` y `stem_terms`, el canal MUST NOT leer el vocabulario, y las raíces entran sin comprobar su prefijo. → `search::tests::stems_without_a_common_ratio_never_read_the_vocabulary`
- H14. Si el vocabulario no se puede leer, el canal MUST buscar con la expresión de hoy, sin raíces. → `search::tests::an_unreadable_vocabulary_brings_no_stems`

La configuración y la evaluación:

- H15. `ScoringConfig::DEFAULT.stem_terms` MUST valer lo que decida la medición, y queda fijado. → `score::tests::scoring_config_default_pins_the_shipped_ranking_literals`
- H16. `rag-eval --sweep-stem-terms` MUST aceptar `on` y `off`, repetidos, cruzarse con los otros ejes y valer con `--lexical-only`. → tests de `cli.rs` y `build_grid` en `main.rs`

Lo que no cambia:
- `search_project`, `identifier_matches` y el visor: sus tests pasan sin tocarlos.
- Nada fuera de `search.rs`, `score.rs`, `store/fts_vocabulary.rs`, `eval_api.rs`, `rag-eval`, los `Cargo.toml` y `Cargo.lock`, y las specs `retrieval` y `eval`.
- No se afloja ni se borra ningún test existente.

## Medición

Con el modelo real, el build de debug de `target-test`, `CARGO_BUILD_JOBS=4` y una corrida por vez. La base es 0.109.0 con sus valores por defecto (`common_term_ratio = 0,1`, `bm25_weight = 0,1`) y `stem_terms` apagado; la variante, lo mismo con `stem_terms` encendido. Base y variante se corren en el mismo momento: el decaimiento lee el reloj.

**Sintéticos.** Golden de 46, golden ampliado y `golden-cross.json`, en corrida normal y en `--agent-view`.

| # | Métrica | Umbral |
|---|---|---|
| S1 | Golden de 46, `--diff` de recall@5 y de `search.found` | más casos mejores o iguales que peores, a lo sumo 2 peores, y `--fail-on-regression` sale con 0 |
| S2 | Ampliado: R@5 de cada subconjunto | no baja en ninguno |
| S3 | Filas de par de idioma de `--diff`, golden de 46 y `golden-cross` | recall@5 y recall@10 no pierden ningún caso (recall@1 se informa: 0.109.0 ya pierde ahí) |
| S4 | `--lexical-only --diff` en el ampliado | al menos 6 mejores y a lo sumo 1 peor |
| S5 | `lexical` del ampliado y `lexical_related` de `--agent-view` | `lexical` 30/30 con R@5 ≥ 0,90 y MRR ≥ 0,80; `lexical_related` todas a la vista no baja de la base |
| S6 | Tokens medios de `search_memory` y de `recall_context`, golden de 46 | a lo sumo +5 % |
| S7 | Latencia p99 de `--agent-view`, golden de 46 | a lo sumo +20 % |

**Búsquedas reales**, con la tubería de 157, 136 y 137 (`docs/eval/real-queries/`, fuera de git): una copia nueva del snapshot `pre-migration` de prod en un home temporal por corrida, el daemon de `target-test`, `--profile dev` y `--port 0`. Prod no se abre. El juez (Sonnet, `judge.md`, a ciegas) califica sólo los pares que todavía no tienen nota.

| # | Métrica | Umbral |
|---|---|---|
| R1 | Consultas cuyo resultado visible tiene una memoria con nota 2 | al menos 6 netas más mejores que peores, p < 0,05 |
| R2 | nDCG@10 medio | no baja |
| R3 | Filas y caracteres visibles por consulta | a lo sumo +10 % |

**Regla de decisión:**
1. Si se cumplen S1 a S7 y R1 a R3: `stem_terms` queda encendido por defecto.
2. Si no: se descarta. Con los números a la vista, la persona elige entre revertir los commits del cambio o dejarlo apagado con su barrido, para medirlo combinado con un cambio futuro.

Un umbral que falla se anota tal cual y no se mueve.

## Decisión

**Raíces por prefijo en la consulta, sin tocar el índice (C).** Es lo que la simulación de 157 midió y lo único que se vuelve atrás sin migración. Lo que cuesta: una raíz no siempre es prefijo de todas sus formas (irregulares), y el prefijo junta palabras que no son de la familia. Las alternativas A (columna de raíces) y B (tokenizer propio) quedan para después, sólo si C mide bien.

**El término exacto se queda y la raíz se suma.** Una fila con la forma exacta casa con las dos frases del OR y suma más bm25 que una con sólo una inflexión (H12): la forma exacta sigue mandando, que es la objeción de V8 a reemplazar el tokenizer. La simulación buscaba sólo la raíz; la alternativa se descarta porque iguala la forma exacta con cualquier palabra del prefijo.

**Las dos raíces, en cada término, sobre la palabra con tildes.** Snowball español quita sufijos con tilde (`-ión`, `-ió`); plegar antes deja «decidió» en `decidi` en vez de `decid` (comprobado con `snowballstemmer`). La simulación plegaba antes: aquí se corrige. Elegir el stemmer por idioma queda fuera (arriba).

**Una raíz común no entra.** Es la regla de 137 aplicada al prefijo: sus filas son la suma de las filas de los términos que empiezan con él, contra el mismo umbral y las mismas filas de referencia. La suma sobrecuenta, así que la regla deja fuera algo de más, nunca de menos. Sin esta regla, `memori*` o `proyect*` volverían a traer filas que sólo comparten una palabra frecuente, que es lo que 137 sacó. Lo que cuesta: una consulta por raíz a `fts5vocab`, con rango sobre `term`.

**Raíces de 3 caracteres o más**, como la simulación. Una de 2 expande a miles de términos y la regla de arriba la sacaría igual.

**El interruptor vive en `ScoringConfig`, como el umbral y el peso**, así se barre con `rag-eval` sin un build por valor. Apagado, nada cambia byte a byte (H1).

**El stemmer: `rust-stemmers` 1.2.0** (MIT/BSD-3, Snowball en Rust, sin código C; lo usa tantivy). La alternativa `stemmer` 0.3.2 enlaza el Snowball de C y agrega un paso de compilación; escribir un recortador de sufijos propio no tiene medición detrás. Es una dependencia nueva: si el cambio se descarta, se va con el revert.

## Pasos

1. Tests H1 a H14 → `rust-stemmers` en `clawg-core`, la expresión con raíces en `lexical_match_expression`, las filas de un prefijo en `fts_vocabulary.rs` y `stem_terms` en `ScoringConfig`, apagado. La spec `retrieval` cambia en el mismo commit. Va en un commit, como los pasos 1 y 2 de 137: la función sin el canal da `dead_code`. Antes de compilar, `cargo clean --target-dir target-test` (cambia `Cargo.lock`).
2. Test H16 → `EvalScoringConfig.stem_terms`, `lexical_search` con el interruptor y `--sweep-stem-terms` en `rag-eval`, con el molde de `--sweep-common-ratio`. La spec `eval` cambia en el mismo commit. Commit.
3. Medir base y variante en los sintéticos. Sin commit: va a `Registro`.
4. Búsquedas reales y juez. La variante es un build de `target-test` con `stem_terms` encendido sin commitear, que se restaura al terminar. Sin commit: va a `Registro`.
5. Según la regla de decisión: fijar el valor por defecto (test H15, commit), o descartarlo como elija la persona.
6. Cierre: la suite y los dos clippy. Revisión con `clawg review` y `change-reviewer` en paralelo. Verificación, archivo y versión.

## Registro

- 2026-12-08: reabierto desde el archivo para medirlo sobre 0.109.0, con el peso BM25 y los términos comunes encendidos.
- 2026-12-08: plan aprobado por la persona, que pidió implementar los pasos de código sin lanzar todavía las revisiones ni las mediciones.
- 2026-12-08, paso 1: una raíz igual al término plegado también entra como prefijo (`"deploy" OR "deploy"*`), como en la simulación de 157: es lo que hace que «deploy» encuentre «deployment». El plan no lo decía; H2 sólo prueba el caso de una raíz distinta.
- 2026-12-08, paso 1: sólo se leen las filas del prefijo de las raíces de los términos raros (`stem_prefixes`, con su test `the_stems_whose_prefix_is_read_are_those_of_the_rare_terms`, que el plan no nombraba): leer las de todos los términos haría un recorrido de `fts5vocab` por cada palabra funcional.
- 2026-12-08, paso 1: `lexical_candidates` pasa a 8 parámetros con `#[expect(clippy::too_many_arguments)]`, como `score_lexical_candidates`. Los tests de H1 a H14 se escribieron antes que el código, pero no compilaban sin la firma nueva, así que se vieron fallar como error de compilación y no uno por uno. El de H12 falló una vez por el corpus de prueba: con 10 filas el prefijo `decision` (2 filas) ya era común a 0,10; ahora siembra 22.
- 2026-12-08, paso 1: el traslado de la carpeta desde el archivo deja rotos los enlaces a `archive/2026-11-22-lexical-stemming/` en `openspec/ideas.md`, `openspec/changes/archive/README.md` y tres documentos archivados; se corrigen al archivar, cuando la carpeta tenga su ruta final.
- 2026-12-08, paso 2: `--sweep-stem-terms` acepta sólo `on` y `off` en minúsculas, y su fragmento de tag es `stemon` o `stemoff`, el último del orden de ejes. Además de los tests de `cli.rs` y `build_grid` que pedía H16, `eval_api.rs` suma `with_stem_terms_overrides_only_stem_terms` y `lexical_search_brings_another_inflection_with_stem_terms`, y `report.rs` comprueba que `stem_terms` se escribe en `scoring_config`. Los pasos 1 y 2 quedan commiteados; la suite completa, los dos clippy, las mediciones (pasos 3 y 4) y las revisiones esperan a que la persona los pida.
- 2026-12-08: la persona pidió medir. Pasos 3 y 4 en `1393f15d`, con el modelo real y el build de debug de `target-test`; base (`stem_terms` apagado) y variante corridas en el mismo momento. Sintéticos con `--sweep-stem-terms off --sweep-stem-terms on` (`docs/eval/results/2026-12-08-real-lst-*.json`, fuera de git); vista del agente y búsquedas reales con dos builds de `target-test` con el valor por defecto cambiado sin commitear y restaurado al terminar (`real-lst-stemoff.jsonl`, `real-lst-stemon.jsonl`). El juez (Sonnet, `judge.md`, a ciegas) calificó en 11 tandas los 304 pares sin nota (`new_pool7.py`, `batches7/`, `qrels2/lst-*.jsonl`); ninguno quedó sin nota.
  - S1 cumple: golden de 46, recall@5 sin cambios, `search.found` 1 mejor y 1 peor, `--fail-on-regression` sale con 0. MRR 4 mejores y 0 peores.
  - **S2 no:** en el ampliado bajan `low_importance` (R@5 1,000 → 0,833), `multi_ref` (0,722 → 0,611) y `natural` (0,500 → 0,478). En total recall@5 2 mejores y 8 peores, recall@10 3 y 11, nDCG@10 7 y 27.
  - **S3 no:** `golden-cross` pierde un caso `es>en` en recall@5 (recall@1 gana 2). El golden de 46 no pierde ninguno.
  - **S4 no:** `--lexical-only` en el ampliado, recall@5 3 mejores y 15 peores (p = 0,0075, `--fail-on-regression` sale con 6); el subconjunto `lexical` cae de R@5 0,90 a 0,67 y de MRR 0,90 a 0,35.
  - **S5 no:** `lexical` del ampliado queda 30/30 con R@5 y MRR en 1, pero `lexical_related` todas a la vista baja de 0,933 a 0,900.
  - S6 cumple: tokens de `search_memory` −1,1 % y de `recall_context` +0,4 %. S7 cumple: latencia p99 −47 % y −78 % (la base cargó el primer pedido; no es una mejora del cambio).
  - **R1 no:** lo visible con una memoria útil baja de 312 a 308 de 343, 6 mejores y 10 peores, p = 0,45. **R2 no:** nDCG@10 de 0,666 a 0,659. R3 cumple: filas +0,1 % y caracteres +0,2 %.
- 2026-12-08: la causa, leída caso por caso en las consultas que empeoran y en la expresión rearmada sobre el snapshot. Cada palabra común de la consulta (no un término común: los raros, como `resumen`, `sesión`, `pasos`, `cambio`, `proyectos`) pasa a casar con hasta tres frases del OR: la exacta, el prefijo de la raíz española y el de la inglesa (`"resumen" OR "resum"* OR "resumen"*`). FTS5 suma el bm25 de cada frase, así que esas palabras pesan dos o tres veces lo que pesaban, mientras lo que nombra la cosa no lleva raíz y pesa igual: un identificador (`CLAWG_TEST_HOME`), las piezas de un nombre o una fecha con guiones (`2026-11-20`, `cobalt-stoat`), los números y las palabras cortas. Así gana una fila que repite el vocabulario general (otros resúmenes de sesión, otros cambios de openspec) sobre la que tiene la fecha o el nombre buscado; en el sintético pasa igual con `multi_ref`, `low_importance` y, en el canal sólo léxico, con los identificadores de `lexical`. Lo agrava la decisión del paso 1 de sumar también la raíz igual al término (`"engram" OR "engram"*`), que duplica el peso de palabras que no tienen otra forma. Además, las dos raíces juntas traen prefijos de falsos amigos: `garden` da `gard`*, `hubo` da `hub`*.
- 2026-12-08: con la medición a la vista, la persona eligió probar una variante en vez de descartarlo: una sola frase por palabra. Cada término raro se busca por la más corta de sus raíces que sea prefijo de su forma plegada y cuyo prefijo no sea común, como prefijo (`deployed` da `"deploy"*`), o por el término exacto si no tiene ninguna (`prefix_stem`); dos palabras con una raíz entran una vez. Es lo que buscaba la simulación de 157, que medía sólo la raíz. Cambia H2 (ahora `a_rare_term_is_searched_by_its_stem_as_a_prefix`, `"deploy"*`) y H12, que la variante abandona a propósito: la forma exacta ya no suma más bm25 que otra inflexión (`the_exact_form_and_an_inflection_are_both_proposed` comprueba que entran las dos). Se suman `two_inflections_of_one_word_enter_once`, `a_common_shortest_stem_gives_way_to_a_longer_one` y `a_stem_that_is_no_prefix_of_the_term_is_not_chosen`. Se mide con los mismos umbrales.
- 2026-12-08: medición de la variante en `f5f77b85`, con su base corrida en el mismo momento (`lst2-*`, `real-lst2-*.jsonl`); el juez calificó en 7 tandas los 166 pares nuevos (`new_pool8.py`, `batches8/`, `qrels2/lst2-*.jsonl`), ninguno sin nota. Contra esa base:
  - S1 cumple: golden de 46, recall@5 1 mejor y 0 peores, `search.found` 1 y 0, `--fail-on-regression` sale con 0 (recall@1 pierde un caso `es>en`).
  - **S2 no:** en el ampliado bajan `low_importance` (R@5 1,000 → 0,917) y `multi_ref` (0,722 → 0,653); suben `natural` (0,500 → 0,522) y `lexical_related` (0,933 → 0,942). En total recall@5 3 mejores y 4 peores, recall@10 2 y 2 (la primera versión: 2 y 8, 3 y 11).
  - S3 cumple: ninguna fila de par pierde casos en recall@5 ni recall@10, ni en el golden de 46 ni en `golden-cross`.
  - **S4 no:** `--lexical-only` en el ampliado, recall@5 11 mejores y 6 peores (pide a lo sumo 1 peor; la primera versión daba 3 y 15). `lexical` ya no se mueve.
  - S5 cumple: `lexical` 30/30 con R@5 y MRR en 1; `lexical_related` todas a la vista 0,933 → 0,933.
  - S6 cumple: tokens de `search_memory` +3,8 % y de `recall_context` −0,6 %.
  - **S7 no, por el número:** latencia p99 de `--agent-view` en el golden de 46 de 19 a 33 ms en `search_memory` y de 23 a 42 ms en `recall_context`; la p50 no cambia (16 y 19 ms), y en la primera medición la base había dado 40 y 118 ms, así que son pocas llamadas lentas de decenas de milisegundos.
  - Búsquedas reales: lo visible con una memoria útil de 311 a 310 de 343, 4 mejores y 5 peores, p = 1 (**R1 no**); nDCG@10 de 0,657 a 0,662 (R2 cumple); filas −0,0 % y caracteres +0,3 % (R3 cumple). La consulta 37 (el resumen de la sesión del 2026-11-20) sigue perdiendo su memoria.
  - La variante saca el daño de la primera versión, pero no deja una mejora que se distinga: las búsquedas reales quedan en un empate y los sintéticos se mueven poco en cada sentido. Por la regla de decisión se descarta; elige la persona entre revertir y dejarlo apagado con su barrido.
- 2026-12-08: con las dos formas medidas, la persona eligió quitar la implementación y archivar el cambio con las mediciones como motivo: «si ya intentamos implementarlo de dos formas fallidas. Quitaria la implementacion directamente si no sirve». `97937764` devuelve el código, la dependencia `rust-stemmers`, `--sweep-stem-terms` y las specs `retrieval` y `eval` a como estaban en 0.109.0 (`68abc855`); `git diff 68abc855 -- . ':!openspec/changes'` queda vacío.
- 2026-12-08: sin código que quede, no se corren la suite ni los dos clippy (el código es byte a byte el de 0.109.0, que los pasó en `528c3e20`) ni las revisiones con `clawg review` y `change-reviewer`, que revisan un cambio del producto. Tampoco se sube la versión: no sale nada, como en los cierres sin código del 2026-11-22.
- 2026-12-08: archivado en `changes/archive/2026-12-08-lexical-stemming/`, con los enlaces a la carpeta vieja (`archive/2026-11-22-lexical-stemming/`) reescritos en `openspec/ideas.md`, el índice del archivo y las exploraciones de memory-score-fusion (136) y lexical-common-terms (137).

## Verificación

Medido el 2026-12-08 con el modelo real y el build de debug de `target-test`, cada forma contra una base corrida en el mismo momento (el decaimiento lee el reloj), sobre 0.109.0 (umbral de términos comunes 0,10 y peso BM25 0,1). Los resultados quedan fuera de git: `docs/eval/results/2026-12-08-real-lst-*` y `-lst2-*`, `docs/eval/real-queries/real-lst*-stem*.jsonl`, y las notas del juez en `qrels2/lst-*.jsonl` (304 pares) y `qrels2/lst2-*.jsonl` (166 pares), ninguno sin nota.

| # | Umbral | Forma 1: el término y sus dos raíces (`848e7c04`) | Forma 2: una raíz por palabra (`f5f77b85`) |
|---|---|---|---|
| S1 | golden de 46: recall@5 y `search.found` | cumple (0 y 0; 1 y 1) | cumple (1 y 0; 1 y 0) |
| S2 | R@5 de cada subconjunto del ampliado no baja | **no**: `low_importance` 1,000 → 0,833, `multi_ref` 0,722 → 0,611, `natural` 0,500 → 0,478 | **no**: `low_importance` 1,000 → 0,917, `multi_ref` 0,722 → 0,653 (`natural` sube a 0,522) |
| S3 | ninguna fila de par pierde casos en recall@5 ni @10 | **no**: un `es>en` en `golden-cross` | cumple |
| S4 | `--lexical-only` en el ampliado: ≥ 6 mejores y ≤ 1 peor | **no**: 3 y 15; `lexical` MRR 0,90 → 0,35 | **no**: 11 y 6 |
| S5 | `lexical` 30/30; `lexical_related` todas a la vista no baja | **no**: 0,933 → 0,900 | cumple (0,933 → 0,933) |
| S6 | tokens a lo sumo +5 % | cumple (−1,1 % y +0,4 %) | cumple (+3,8 % y −0,6 %) |
| S7 | latencia p99 a lo sumo +20 % | cumple | **no** por el número: 19 → 33 ms y 23 → 42 ms, con la p50 igual |
| R1 | lo visible con una memoria útil: ≥ 6 netas, p < 0,05 | **no**: 312 → 308, 6 mejores y 10 peores | **no**: 311 → 310, 4 mejores y 5 peores |
| R2 | nDCG@10 no baja | **no**: 0,666 → 0,659 | cumple: 0,657 → 0,662 |
| R3 | filas y caracteres a lo sumo +10 % | cumple | cumple |

**Qué empeora y por qué.** En la forma 1, cada palabra rara de la consulta casa con hasta tres frases del OR (la exacta y los prefijos de sus raíces española e inglesa), y FTS5 suma el bm25 de cada una: el vocabulario general (`resumen`, `sesión`, `pasos`, `cambio`) pesa el doble o el triple, mientras lo que nombra la cosa no lleva raíz y pierde peso relativo: un identificador, las piezas de un nombre o una fecha con guiones (`2026-11-20`, `cobalt-stoat`), los números y las palabras cortas. Gana entonces una fila que repite ese vocabulario sobre la que tiene la fecha o el nombre: «Resumen de la última sesión del 2026-11-20» trae resúmenes de otras fechas. Las dos raíces juntas traen además prefijos de falsos amigos (`garden` da `gard`*, `hubo` da `hub`*). La forma 2, con una sola frase por palabra, saca ese daño, pero lo que las raíces traen (otra inflexión de la palabra buscada) queda compensado por lo que desplazan (filas parecidas que sacan a la buscada del top), y no queda una ganancia que se distinga.

**Decisión.** Por la regla escrita antes de medir, ninguna forma queda. La persona eligió quitar la implementación en vez de dejarla apagada. Los enfoques que la exploración dejó para después, una columna de raíces en el índice (A) y un tokenizer propio (B), tampoco se abren: las dos piden una migración, y la medición no dejó nada claro que sólo ellas cubran.

**Pendiente en local.** Nada.
