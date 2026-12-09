# bm25-same-language — Plan

Corre en: local · Necesita a la persona: para aprobar el plan y para correr el juez de las búsquedas reales

## Problema

Desde 0.109.0 cada hit con coseno re-escalado sobre el piso vale `(1 − w)·cos' + w·bm25'`, con `w = 0,1` (`crates/clawg-core/src/memory/retrieval/score.rs:294`, `:199`). Un hit que el canal léxico no trajo tiene `bm25' = 0` (`search.rs:531`, `:1284`), así que su relevancia baja a `0,9·cos'`, mientras una fila que comparte palabras con la consulta suma hasta `0,1`.

Una memoria escrita en otro idioma que la pregunta casi nunca comparte palabras con ella. Por eso el término la castiga siempre: pierde un 10 % frente a las filas del idioma de la pregunta, que además suman su `bm25'`. Es lo que midieron los dos cambios que lo encendieron:

- memory-score-fusion (136), con `w = 0,1`: recall@10 del golden de 46 perdió 5 casos, 4 de ellos preguntas en español con la respuesta en inglés (`es>en`), desplazadas por filas que comparten palabras con la pregunta ([Verificación](../2026-12-07-memory-score-fusion/plan.md#verificación)).
- lexical-common-terms (137), lo que salió en 0.109.0: recall@1 pierde 3 casos en `golden-cross` y 1 `es>en` en el golden de 46, y el MRR de `golden-cross` baja de 0,713 a 0,683 ([Verificación](../2026-12-08-lexical-common-terms/plan.md#verificación)). La persona lo aceptó con esos números.

Las dos mediciones dejaron anotada la misma forma del cambio: no sumar el término cuando la pregunta y la memoria están en idiomas distintos.

Los dos idiomas ya se conocen. Cada fila guarda el suyo al insertarse (`memory.lang`, V22; `store_insert.rs:485`, `language::detect` sobre el texto guardado), con `en`, `es`, `und` o NULL hasta que el mantenimiento la clasifica. La consulta se detecta con la misma función (`search.rs:915`).

## Objetivo y fuera de alcance

Sirve al objetivo 1: encontrar mejor lo guardado. Una fila escrita en el otro idioma que la consulta se puntúa como si el término no existiera, con `cos'` entero, y las demás como hoy. Detrás de un campo de `ScoringConfig`, apagado hasta medir, para que la base y la variante se corran con el mismo binario.

Fuera de alcance:
- Cambiar `bm25_weight`, `common_term_ratio`, el piso de coseno o el bono léxico.
- Qué filas trae el canal léxico: sigue igual, en los dos idiomas.
- La búsqueda de docs (`search_project`), que no usa el término.
- Mejorar el detector de idioma o clasificar las filas que siguen en NULL.
- La línea del otro idioma del puente (LP8 de `specs/mcp`).

## Hecho

- H1. Dada una consulta con idioma detectado y una fila sobre el piso con `lang` del otro idioma (`en` frente a `es`), con el campo encendido, su relevancia MUST ser `max(cos', (1 − w)·cos' + w·bm25')`: con `bm25' ≤ cos'`, bit a bit la que tendría con `w = 0`. (Cambiado el 2026-12-09; antes `cos'` siempre, ver Registro.) → `score::tests::a_row_in_the_other_language_keeps_the_higher_of_its_cosine_and_the_term`
- H2. Dada una fila en el idioma de la consulta, con el campo encendido, su relevancia MUST ser `(1 − w)·cos' + w·bm25'`, como hoy. → `score::tests::a_row_in_the_query_language_keeps_the_bm25_term`
- H3. Dada una consulta sin idioma detectado, o una fila con `lang` en `und` o NULL, su relevancia MUST ser la de hoy. → `score::tests::an_unknown_language_keeps_the_bm25_term`
- H4. Con el campo apagado, el score de cualquier hit MUST ser bit a bit el de hoy, en cualquier idioma. → `score::tests::the_language_gate_off_scores_as_today`
- H5. Una fila bajo el piso MUST seguir en 0 con el campo encendido, en cualquier idioma. → `score::tests::a_row_below_the_floor_stays_at_zero_in_any_language`
- H6. En una búsqueda real sobre un store con filas en los dos idiomas, una fila del otro idioma MUST llegar al puntaje con su idioma marcado, tanto por el brazo de vectores como por el de candidatos léxicos. → `search::tests::both_arms_mark_a_row_in_the_other_language`
- H7. `rag-eval` MUST aceptar `--sweep-bm25-same-language`, que corre cada caso con el campo apagado y encendido y los reporta como dos puntos del barrido, con el valor en `scoring_config` del JSON. → `cli::tests::the_same_language_sweep_parses` y `report::tests::the_scoring_config_carries_the_language_gate`
- H8. `ScoringConfig::DEFAULT` MUST llevar el valor que fije la regla de decisión, y un test lo fija con el aviso de volver a medir, como `bm25_weight` (`score.rs:438`). → `score::tests::the_default_scoring_config_is_pinned`
- No cambia nada fuera de `memory/retrieval/score.rs`, `memory/retrieval/search.rs`, `crates/clawg-eval/src/bin/rag-eval/` y `openspec/specs/retrieval/spec.md`.
- No se afloja ni se borra ningún test existente.

## Medición

Con el modelo real, el build de debug de `target-test` y una corrida por vez. La base es 0.109.1 con el campo apagado (`w = 0,1`, `common_term_ratio = 0,1`), corrida en el mismo momento que la variante, porque el decaimiento lee el reloj. Golden de 46, golden ampliado y `golden-cross.json`, en corrida normal y en `--agent-view`.

Los umbrales se fijan antes de medir:

| # | Métrica | Umbral |
|---|---|---|
| L1 | recall@1 de las filas de par cruzado (`es>en`, `en>es`) de `--diff`, en el golden de 46 y en `golden-cross` juntos | más casos mejores que peores |
| L2 | recall@5 de las filas del mismo idioma (`es>es`, `en>en`) en los dos golden | ninguna pierde un caso |
| L3 | MRR de `golden-cross` | sube |
| U1 | `lexical_related` con todas las esperadas a la vista | no baja de la base |
| U2 | `lexical` | 30/30, R@5 ≥ 0,90, MRR ≥ 0,80 |
| U3 | golden de 46, recall@5 y `search.found` | más casos mejores o iguales que peores, a lo sumo 2 peores y ninguna primaria `regressed` |
| U4 | R@5 de cada subconjunto del ampliado | no baja |
| U6 | tokens medios de `search_memory` y `recall_context` | a lo sumo +10 % |
| U7 | latencia p99 de `--agent-view` | a lo sumo +20 % |

L1 a L3 son el objetivo del cambio. U1 a U7 son los umbrales de 136 y 137 sin tocar, para que la variante no rompa lo que esos dos ganaron. R1 no pide 6 netas, como en 136: el cambio sólo mueve filas del otro idioma, y en las búsquedas reales se le pide que no empeore.

**Búsquedas reales**, con la tubería de 157 (`docs/eval/real-queries/`, fuera de git): una copia nueva del snapshot `pre-migration` de prod en un home temporal, el daemon de `target-test`, `--profile dev` y `--port 0`. Prod no se abre. El juez (Sonnet, `judge.md`, a ciegas) califica sólo los pares que todavía no tienen nota.

| # | Métrica | Umbral |
|---|---|---|
| R1 | consultas cuyo resultado visible trae una memoria útil | no hay más peores que mejores |
| R2 | nDCG@10 medio | no baja |
| R3 | filas y caracteres visibles por consulta | a lo sumo +10 % |

**Regla de decisión:** si la variante cumple L1 a L3, U1 a U7 y R1 a R3, el campo queda encendido por defecto. Si no, queda apagado y el código se revierte, como lexical-stemming. Un umbral que falla se anota tal cual y no se mueve.

## Decisión

Lo que falta decidir es qué significa «no sumar el término» con una suma convexa.

- **Elegido: la fila del otro idioma vale `cos'` entero.** Es lo que haría la búsqueda si el término no existiera para ella. Ataca la pérdida medida: la respuesta en inglés deja de perder el 10 % frente a las filas en español que comparten palabras con la pregunta.
- **Descartado: dejarle `bm25' = 0`.** Se escribe con un `if`, pero no cambia nada: una fila del otro idioma ya tiene `bm25'` casi siempre en 0, porque no comparte palabras con la consulta, y sigue valiendo `0,9·cos'`.
- **Descartado: apagar el término para toda la consulta cuando el store tiene filas en los dos idiomas.** Le saca a las consultas del mismo idioma lo que ganaron en 136 y 137 (nDCG@10 de 0,582 a 0,670 en las búsquedas reales).

El riesgo del elegido es el inverso: una fila en inglés gana un 10 % frente a una en español sin palabras compartidas, en una pregunta en español. L2 lo vigila.

## Pasos

1. H1 a H5 y H8 fallan → `RawHit` gana el idioma de la fila frente al de la consulta, `ScoringConfig` gana el campo (apagado) y `score()` saltea el término para la fila del otro idioma. La spec `retrieval` dice la regla. Un commit.
2. H6 falla → las dos consultas de candidatos traen `m.lang`, y la búsqueda detecta el idioma de la consulta una vez y marca cada hit. Un commit.
3. H7 falla → `rag-eval` gana `--sweep-bm25-same-language`. Un commit.
4. Medir los sintéticos y las búsquedas reales, anotarlo en Verificación y fijar el valor por la regla de decisión (H8), o revertir. Un commit.
5. La suite y los dos clippy, la revisión de dos revisores, el archivo y la subida del minor.

## Registro

- 2026-12-08: la persona aprobó el plan («Si avanza con la validacion») y con eso el juez de las búsquedas reales.
- 2026-12-08: paso 1 en `885eaad6`. H8 es el test que ya fijaba los literales, `scoring_config_default_pins_the_shipped_ranking_literals`, no uno nuevo con otro nombre. Además de H1 a H5, `a_row_is_in_the_other_language_only_when_both_are_known_and_differ` prueba la regla pura `in_other_language`.
- 2026-12-08: paso 2 en `47610452`. H6 llama a los dos brazos directamente. Como un brazo que siempre recibiera `None` como idioma de la consulta pasaría H6, se sumó `a_search_reads_the_query_language_only_with_the_gate_on`, que pasa por la búsqueda entera. Los dos tests fallan con una mutación: un brazo que no marca el idioma, o una búsqueda que no lo detecta.
- 2026-12-08: paso 3 en `0d5ae864`. Desvíos: el flag toma un valor (`--sweep-bm25-same-language off|on`, repetible) como los otros barridos, en vez de correr los dos sin valor. También se tocó `crates/clawg-core/src/eval_api.rs`, que copia los campos de `ScoringConfig` que barre `rag-eval` y no estaba en la lista de archivos. `--agent-view` no admite barridos, así que la vista del agente y las búsquedas reales se miden con un build que enciende el campo por defecto sin commitearlo, como en 136 y 137.
- 2026-12-09: medición sintética en `0d5ae864`, con el modelo real y el build de debug de `target-test`. La base (apagado) y la variante (encendido) se corrieron juntas con `--sweep-bm25-same-language off --sweep-bm25-same-language on` (`docs/eval/results/2026-12-09-real-bsl-sweep*-bm25lang-{all,same}.json`, fuera de git).
  - **L1 cumple:** `recall@1` de los pares cruzados gana 4 casos y no pierde ninguno: 1 `es>en` en el golden de 46, y en `golden-cross` 2 `es>en` y 1 `en>es`.
  - **L2 cumple:** `es>es` y `en>en` no mueven ningún caso en los tres golden.
  - **L3 cumple:** el MRR de `golden-cross` sube de 0,683 a 0,718.
  - **U1 y U2 cumplen:** `lexical_related` y `lexical` (30/30) no cambian en el ampliado.
  - U3, en lo medido: en el golden de 46, `recall@5` da 0 mejores y 1 peor. `search.found` sale de la vista del agente, que no se corrió.
  - **U4 no cumple:** en el ampliado bajan `multi_ref` (R@5 0,722 → 0,681; R@10 1,000 → 0,958) y `natural` (R@5 0,500 → 0,478). En total, `recall@5` da 0 mejores y 2 peores y `nDCG@10` 1 y 5.
  - Por qué: una fila del otro idioma también pierde el término cuando sí comparte palabras con la consulta, como un nombre, `Rust` o un identificador. El Problema suponía que esas filas casi nunca las comparten. «¿Qué herramienta de línea de comandos escribimos en Rust…?» gana el primer puesto en el golden de 46, pero en el ampliado su fila esperada, en inglés, baja del puesto 2 al 8: pierde su `bm25'` frente a las otras filas en inglés. Los dos casos de `multi_ref` (`scarlet-lynx`, `cobalt-marten`) pierden por otra causa, que se vio al leer los rankings de la segunda forma: son preguntas en inglés, y las filas en español que no las responden (`s-mr-07-2`, `s-lo-01-4`, `s-hi-07-2`) recuperan su parte `w` y pasan delante de una fila esperada.
  - Por la regla de decisión, la variante se descarta. No se corrieron la vista del agente ni las búsquedas reales.
- 2026-12-09: la persona eligió probar otra forma en vez de revertir. La fila del otro idioma se queda con el mayor de los dos puntajes, `max(cos', (1 − w)·cos' + w·bm25')`: sin castigo cuando no comparte palabras, y con el término cuando le suma. Se mide con los mismos umbrales y la misma regla. Primero los sintéticos; la vista del agente y las búsquedas reales con el juez, sólo si pasan. H1 pasa a ser `a_row_in_the_other_language_keeps_the_higher_of_its_cosine_and_the_term`. El test de los dos brazos usa `bm25' = 0`, porque con 1 el término gana y la fila mal marcada no se distinguía. Las tres mutaciones (cada brazo sin marca, la búsqueda sin detectar el idioma) siguen fallando.
- 2026-12-09: medición sintética de la segunda forma en `38c14882`, igual que la primera (`docs/eval/results/2026-12-09-real-bsl2-sweep*-bm25lang-{all,same}.json`, fuera de git).
  - **L1 cumple:** `recall@1` de los pares cruzados gana 2 casos `es>en` en `golden-cross` y no pierde ninguno.
  - **L2 cumple:** `es>es` y `en>en` no mueven ningún caso.
  - **L3 cumple:** el MRR de `golden-cross` sube de 0,683 a 0,711.
  - **U1 y U2 cumplen.** U3, en lo medido: el golden de 46 no mueve ningún caso en `recall@5`, y `nDCG@10` da 4 mejores y 0 peores.
  - **U4 no cumple:** `natural` ya no baja, pero `multi_ref` sí, por los mismos dos casos (R@5 0,722 → 0,681). En el ampliado, `recall@5` da 0 mejores y 1 peor y `nDCG@10` 1 y 3.
  - Por qué: es el riesgo que anotaba la Decisión, en sentido inverso al que vigilaba L2. Una fila en español sin palabras en común con una pregunta en inglés recupera su parte `w` y sube sobre las filas en inglés que no comparten el término. Las preguntas de `multi_ref` no llevan `query_lang` en el golden, así que esos casos no entran en las filas por par de `--diff` ni en L2.
  - Cualquier forma que le devuelva su parte `w` a la fila del otro idioma sube también las que no responden; y cualquier forma que no se la devuelva deja la pérdida de antes. Medir de esa manera no deja nada que distinguir.
- 2026-12-09: por la regla de decisión y lo acordado con la persona antes de medir la segunda forma («si no pasa, se revierte»), se revirtió el código en `d0be4fe3`: el código queda igual al de `1b719744` (0.109.1). No se corrieron la vista del agente ni las búsquedas reales, y el juez no calificó ningún par.

## Verificación

Medido el 2026-12-09 con el modelo real y el build de debug de `target-test`, cada forma contra una base corrida en el mismo momento (Registro).

| # | Umbral | Primera forma (`cos'` sin el término) | Segunda forma (el mayor de los dos) |
|---|---|---|---|
| L1 | `recall@1` cruzado: más mejores que peores | 4 y 0 | 2 y 0 |
| L2 | `recall@5` del mismo idioma: ninguno pierde | cumple | cumple |
| L3 | MRR de `golden-cross` sube | 0,683 → 0,718 | 0,683 → 0,711 |
| U1 | `lexical_related` no baja | cumple | cumple |
| U2 | `lexical` 30/30 | cumple | cumple |
| U3 | golden de 46, `recall@5` | 0 y 1 (sin `search.found`) | 0 y 0 (sin `search.found`) |
| U4 | ningún subconjunto del ampliado baja en R@5 | **no:** `multi_ref` 0,722 → 0,681, `natural` 0,500 → 0,478 | **no:** `multi_ref` 0,722 → 0,681 |
| U6, U7, R1 a R3 | | no medidos | no medidos |

**Resultado.** Las dos formas fallan U4 y se revirtieron (`d0be4fe3`). Archivado sin código; no sube la versión.

**Cierre.** El código revertido es el de `1b719744`, donde la suite y los dos clippy pasaron. Sin código propio, no hubo revisión.

**Pendiente en local.** Nada. Los resultados (`docs/eval/results/2026-12-09-real-bsl*`) quedan fuera de git.
