# eval — Especificación

Fuente de verdad del comportamiento actual de la evaluación de recuperación: el generador sintético de `golden-mine synth`, la etiqueta de subconjunto y el idioma de la consulta en el golden set, sus casos sin respuesta y de versión nueva, el reporte de `rag-eval` (por subconjunto, por pareja de idiomas consulta–fila, aciertos estrictos y parciales con intervalo, partición calibración/prueba), la comparación de dos corridas con `--diff` y su corte por pareja, el brazo sólo léxico, los intrusos del audit, el barrido de contradicciones, `conflict-eval` (el detector de contradicciones entero, sobre pares etiquetados y un flujo de saves), `revision-eval` (qué cambia la clave de tema, sobre cadenas de versiones y sobre el export de un store real), `rag-eval --docs` (la medición del índice de la documentación y el código de un proyecto, [`specs/project-docs`](../project-docs/spec.md), sin los docs que citan sus preguntas, con su archivo de resultados y su `--diff`, y lo que cuesta ese índice: su memoria de vectores, los tokens, el reparto por área y el bloque `index` del archivo de resultados), `rag-eval --background` (medir sobre la copia de un snapshot real, con casos que citan su save por origen y nombran su proyecto), el banco de rendimiento del daemon y `perf-bench diff`, la baseline medida, y de `agent-eval` el arnés (las tareas, los brazos, la siembra, el stream, el puntaje, la corrida en seco, el corredor, el reporte y los costos) y lo que mide la entrega de reglas (la siembra de reglas, de lo que dijo la persona y del ruido, los brazos `l0`, `l1` y `l2`, el registro de instrucciones y los tokens del primer pedido) y las sesiones, el relevo y los artefactos (tareas de varias sesiones, la corrida bifurcada, el camino de un hecho, los artefactos y el reporte por forma, ruido y par).

**Origen:**
- [eval-golden-expansion](../../changes/archive/2026-10-12-eval-golden-expansion/proposal.md), archivado el 2026-10-12.
- [project-indexing](../../changes/archive/2026-10-15-project-indexing/proposal.md), archivado el 2026-10-15 (sólo "Barrido de contradicciones" y "`rag-eval --docs`").
- [docs-refresh-background](../../changes/archive/2026-10-22-docs-refresh-background/proposal.md), archivado el 2026-10-22 (sólo el fallo de `rag-eval --docs` por un doc que no se pudo embeber).
- [eval-rigor](../../changes/archive/2026-10-15-eval-rigor/proposal.md), archivado el 2026-10-15 (casos `unanswerable` y `update`, aciertos, procedencia, partición, `--diff`, brazo sólo léxico y el piso léxico de la baseline).
- [english-recall](../../changes/archive/2026-10-17-english-recall/proposal.md), archivado el 2026-10-17 (idioma de la consulta, `by_pair`, el corte por pareja de `--diff` y la baseline por pareja).
- [memory-rank-fusion](../../changes/archive/2026-10-17-memory-rank-fusion/proposal.md), archivado el 2026-10-17 (`all_hit_rate` de agent-view, el subconjunto `lexical_related` y su baseline).
- [conflict-candidates](../../changes/archive/2026-10-18-conflict-candidates/proposal.md), archivado el 2026-10-18 (sólo «`conflict-eval`: el detector entero» y su baseline).
- [revision-eval](../../changes/archive/2026-10-21-revision-eval/proposal.md), archivado el 2026-10-21 (sólo «`revision-eval`: revisiones por clave» y su baseline).
- [language-preference](../../changes/archive/2026-10-23-language-preference/proposal.md), archivado el 2026-10-23 (sólo «`rag-eval --lang-detect`», LP15 de esa spec).
- [agent-language](../../changes/archive/2026-10-23-agent-language/proposal.md), archivado el 2026-10-23 (sólo la línea del aviso en español en «`chains`: lo que cuesta la clave (M4)»; el parser que lee las respuestas vacías en los dos idiomas, AL7 de esa spec, está en [`specs/retrieval`](../retrieval/spec.md), y la paridad español contra inglés y el store mezclado, sus M1 y M2, no se midieron: piden el golden pareado y el modelo real).
- [ranking-at-scale](../../changes/archive/2026-10-29-ranking-at-scale/proposal.md), archivado el 2026-10-29 (sólo el paso 1: «`rag-eval --background`: medir a escala» y «A escala» en la baseline; el peso de los resúmenes y la puerta de abstención se cerraron sin código en sus puertas).
- [docs-index-cost](../../changes/archive/2026-10-31-docs-index-cost/proposal.md), archivado el 2026-10-31, que sale en 0.69.0 (sólo IC3 a IC8: la memoria de vectores de `rag-eval --docs`, los tokens, el reparto por área y el bloque `index` del archivo de resultados, en «`rag-eval --docs`: medir el índice de documentación», y «Índice de docs» en la baseline). Las fases del refresco que mide (IC1 e IC2) están en [`specs/project-docs`](../project-docs/spec.md), «Refresco incremental».
- [perf-bench](../../changes/archive/2026-10-31-perf-bench/proposal.md), archivado el 2026-10-31, que sale en 0.70.0 (sólo «Banco de rendimiento del daemon» y su baseline).
- [docs-search-quality](../../changes/archive/2026-10-31-docs-search-quality/proposal.md), archivado el 2026-10-31, que sale en 0.71.0 (sólo DQ1 a DQ5: los docs que citan una pregunta fuera del corpus medido, el golden inválido, el archivo de resultados de docs, su `--diff` y el golden de 40, en «`rag-eval --docs`: medir el índice de documentación», y la calidad en «Índice de docs», en la baseline). Sus pasos 2 a 4 (una expresión léxica propia de docs, los identificadores partidos y un prefijo de pasaje para docs) no entraron: los que se midieron no pasaron su puerta, y los léxicos que faltan no se pueden medir con este golden ([verify](../../changes/archive/2026-10-31-docs-search-quality/verify.md)).
- [docs-index-speed](../../changes/archive/2026-11-01-docs-index-speed/proposal.md), archivado el 2026-11-01, que sale en 0.73.0 (sólo IS3 e IS15: `padded_sorted_queue` y el aviso de relleno, en IC6 de «`rag-eval --docs`: medir el índice de documentación», y lo medido en «Índice de docs», en la baseline). El orden y la cola con que el refresco embebe (IS1, IS2 e IS7 a IS14) están en [`specs/project-docs`](../project-docs/spec.md), «La cola del refresco».
- [retire-legacy-kinds](../../changes/archive/2026-11-07-retire-legacy-kinds/proposal.md), archivado el 2026-11-07, que sale en 0.79.0 (RL10, al final de esta spec). Los requisitos de ese cambio se numeran R1 a R10 allí y RL1 a RL10 acá, para no chocar con los ids de cada spec.
- [memory-delivery](../../changes/archive/2026-11-13-memory-delivery/proposal.md), archivado el 2026-11-13, que sale en 0.86.0 (MD1 a MD7, en «`agent-eval`: las reglas, el ruido y los brazos de entrega», al final de esta spec). Sólo entró su paso 1, que es del arnés: la campaña que corrió con él no dio ganador, así que nada cambió en el producto ([verify](../../changes/archive/2026-11-13-memory-delivery/verify.md#la-campaña-2026-11-11)).
- [agent-eval](../../changes/archive/2026-11-17-agent-eval/proposal.md), archivado el 2026-11-17, que sale en 0.88.0 (AE1 a AE9, en «`agent-eval`: el arnés», antes de la sección de memory-delivery). Es la base del arnés y no toca el producto; memory-delivery se archivó antes porque se aplicó sobre ella sin esperar a su archivado.
- [agent-eval-sessions](../../changes/archive/2026-11-17-agent-eval-sessions/proposal.md), archivado el 2026-11-17, que sale en 0.88.0 (AS1 a AS22, en «`agent-eval`: las sesiones, el relevo y los artefactos», al final de esta spec; AS1 reemplaza el orden del `MEMORY.md` de `a4` en MD3). La campaña que corrió con él está en su [verify](../../changes/archive/2026-11-17-agent-eval-sessions/verify.md#la-campaña).
- [protocol-block](../../changes/archive/2026-11-17-protocol-block/proposal.md), archivado el 2026-11-17, que sale en 0.88.0 (sólo PB7, el brazo `a3-short`, en «`agent-eval`: el brazo `a3-short`», al final de esta spec). Sus otros requisitos están en [`specs/setup`](../setup/spec.md), [`specs/doctor`](../doctor/spec.md), [`specs/hooks`](../hooks/spec.md) y [`specs/preferences`](../preferences/spec.md).
- [repeated-errors](../../changes/archive/2026-11-19-repeated-errors/proposal.md), archivado el 2026-11-19, que sale en 0.90.0 (sólo RE9, el brazo `a3-notools`, en «`agent-eval`: el brazo `a3-notools`», al final de esta spec). Sus otros requisitos están en [`specs/setup`](../setup/spec.md), [`specs/doctor`](../doctor/spec.md) y [`specs/hooks`](../hooks/spec.md).
- [contract-diet](../../changes/archive/2026-11-20-contract-diet/proposal.md), archivado el 2026-11-20, sale en 0.92.0 (sólo CD5, el brazo `a3-full`, en «`agent-eval`: el brazo `a3-full`», después del brazo `a3-short`). Sus otros requisitos están en [`specs/setup`](../setup/spec.md) y [`specs/doctor`](../doctor/spec.md).

## Definiciones

- **Golden set:** el JSON que lee `rag-eval` (`docs/eval/golden.json`, fuera de git): `corpus`, `retrieval_cases` y pares. El parseo usa `deny_unknown_fields` en todos sus tipos (`crates/clawg-eval/src/bin/rag-eval/golden.rs:31`).
- **Subconjunto:** `CaseSubset` (`golden.rs:98`): `natural`, `lexical`, `lexical_related`, `multi_ref`, `high_importance`, `low_importance`, `long`, `update` o `unanswerable`. Los casos del golden set original son `natural`.
- **Set generado:** la salida de `golden-mine synth`: todas las filas, casos y pares de la base sin cambios, seguidos de lo que agrega el generador (`synth::generate`, `crates/clawg-eval/src/bin/golden-mine/synth/mod.rs:69`).
- **Distractor:** fila sintética que ningún caso espera.
- **Caso activo:** caso que entra a las métricas ordenadas; los `known_red` y los `unanswerable` no entran.
- **Intruso:** la fila no esperada que aparece en el top-5 (`INTRUDER_DEPTH`, `crates/clawg-eval/src/bin/rag-eval/audit.rs:52`) de más casos activos de un subconjunto.
- **Caso movido:** en `--diff`, un caso unido por `query` en los dos archivos cuya métrica es mejor o peor en el segundo. En las métricas de recuperación, mejor es mayor; en tokens, menor.
- **p exacto:** el p de dos colas de la binomial exacta con p = 0,5 sobre los casos movidos, que en datos pareados es el test exacto de McNemar (`mcnemar_exact`, `crates/clawg-eval/src/bin/rag-eval/stats.rs:13`).
- **Métrica primaria:** R@5 de `retrieval` y `search.found` de `agent_view`. Las demás son informativas y nunca hacen fallar un diff.
- **Acierto estricto en k:** todas las esperadas en el top-k (`recall@k` = 1). **Parcial:** al menos una (`recall@k` > 0).
- **Partición:** `calibration` o `test`, según el sha256 de la consulta. Una constante nueva se elige leyendo `calibration` y se reporta sobre `test`.
- **Pareja:** el idioma de la consulta y el de las filas esperadas de un caso, escrita `consulta>fila` (`es>en`). El de la consulta es `query_lang`; el de las filas, el `lang` en que coinciden todas sus esperadas (`case_lang`). Un caso al que le falta alguno de los dos no tiene pareja, y sigue contando en todo lo demás.

## Generador sintético (`golden-mine synth`)

```
golden-mine synth --base <path> --out <path> --seed <N> [--distractors N]
```

### Determinismo

Con la misma base, la misma semilla y el mismo código, `synth` MUST producir un archivo idéntico byte a byte; con otra semilla MUST producir otro. El generador es puro: SplitMix64 propio (`synth/rng.rs`), sin dependencias nuevas, y `run_synth` (`golden-mine/main.rs:297`) vuelve antes de `production_base_dir`, así que MUST NOT leer `~/.clawg*` ni la red.

#### Escenario: misma semilla
- GIVEN dos corridas con semilla 7 y el mismo tamaño
- WHEN se comparan los archivos generados
- THEN son idénticos byte a byte

#### Escenario: otra semilla
- GIVEN corridas con semillas 7 y 8
- THEN los archivos difieren

**Tests:** `the_same_seed_gives_the_same_set_and_another_seed_a_different_one` (`synth/mod.rs`) y `the_same_seed_gives_identical_bytes_and_another_seed_does_not` (`crates/clawg-eval/tests/synth_roundtrip.rs`).

### La base no se toca

`--out` MUST ser distinto de `--base`, comparado por nombre (`parse_synth_args`, `golden-mine/main.rs:118`) y por ruta canónica (`run_synth`). La base sólo se lee. Al terminar, `synth` imprime el sha256 de la base y el de la salida.

#### Escenario: generador no toca lo natural
- GIVEN un `golden.json` existente
- WHEN se ejecuta el generador
- THEN el contenido de `golden.json` queda intacto

**Tests:** `the_base_file_is_left_untouched` y `writing_over_the_base_is_refused` (`synth_roundtrip.rs`), `synth_refuses_to_write_over_its_base` (`golden-mine/main.rs`).

### Composición

El tamaño es `--distractors` (`DEFAULT_DISTRACTORS` = 500, `synth/mod.rs:17`); es lo único que escala (`Sizes`, `synth/mod.rs:56`). La salida SHALL incluir:

- **Distractores** (500 por defecto). Cada uno mezcla términos de dos filas base del mismo `(memory_type, lang)`. Su largo MUST llegar a la mediana de largo de las filas base de su grupo, salvo que ya encadene 3 marcos (`MAX_CHAINED_FRAMES`). Ningún distractor MUST compartir una secuencia de 6 palabras seguidas con una fila base (`COPY_RUN_WORDS`, hasta `MAX_COPY_RETRIES` = 50 reintentos).
- **30 casos `lexical`** (`LEXICAL_FAMILIES`), en familias de 8 filas:
  - la esperada menciona el identificador al pasar, dentro de un marco distinto del que parafrasea la consulta;
  - los 7 hermanos usan ese marco, con identificadores del mismo prefijo cuyos dígitos son una permutación de los de la esperada o difieren en ±1 en el último dígito (`near_identifiers`, `synth/mod.rs:251`);
  - el identificador consultado MUST aparecer en una sola fila de todo el corpus de salida.
- **30 casos `lexical_related`** (16 en inglés y 14 en español, con `query_lang` igual al idioma de sus filas). Cada uno tiene una consulta que nombra un identificador (función o código de error) y un tema identificado por un nombre clave:
  - `expected_refs`: la fila con el identificador y tres filas del mismo tema y nombre clave que no lo tienen;
  - `corpus_refs`: esas cuatro y cuatro hermanas con identificadores vecinos (los mismos dígitos en otro orden, o el último a un paso) que no hablan del tema;
  - los identificadores MUST NOT repetirse con los de `lexical` ni aparecer en la base.
  
  Las filas y los casos de los demás subconjuntos MUST NOT cambiar al agregar estos.
- **12 casos `multi_ref`** (`MULTI_REF_TOPICS`). Cada clave tiene 8 filas de aspectos que la nombran; la consulta pide 2 o 3 aspectos y sólo esas filas son `expected_refs`.
- **12 casos `high_importance` y 12 `low_importance`** (`CONTESTED_CASES`), cada uno sobre una clave con 6 filas de aspectos (`CONTESTED_POOL`) y una consulta por un aspecto:
  - en `high_importance`, la esperada tiene importancia en [8, 10] y las otras 5, en [3, 5];
  - en `low_importance`, la esperada tiene importancia en [3, 5] y las otras 5, en [8, 10].
- En total, al menos 20 filas con `importance` en [8, 10], de ellas al menos 10 con `importance >= 9`.

Toda `expected_ref` MUST existir en el corpus del caso. Los mínimos de casos y de filas de importancia se mantienen a cualquier tamaño, también con 0 distractores.

#### Escenario: conteos mínimos
- GIVEN una corrida con valores por defecto
- THEN hay >= 500 distractores, >= 30 casos léxicos, >= 10 multi-referencia, >= 10 `high_importance`, >= 10 `low_importance`, >= 20 filas con importancia 8-10 y >= 10 con >= 9

#### Escenario: hermano léxico
- GIVEN un caso léxico
- THEN el identificador consultado aparece sólo en la esperada
- AND cada hermano tiene un identificador del mismo prefijo, distinto del consultado, cuyos dígitos son una permutación o un ±1 en el último dígito
- AND el marco de la esperada no es el de los hermanos

#### Escenario: distractor sin copia
- GIVEN cualquier distractor
- THEN no comparte ninguna secuencia de 6 palabras seguidas con ninguna fila base
- AND su largo es >= la mediana de su grupo, o encadena 3 marcos

#### Escenario: entidad concurrida
- GIVEN un caso `multi_ref`, `high_importance` o `low_importance`
- THEN las filas que nombran su clave son más que las esperadas (8 en `multi_ref`, 6 en los de importancia), y las no esperadas tratan otro aspecto
- AND las importancias de la esperada y de las competidoras caen en los rangos de su subconjunto

#### Escenario: tamaño pequeño
- GIVEN `--distractors` menor que 500
- THEN sólo cambia el número de distractores

**Tests** (`synth/mod.rs`, mod tests): `the_default_size_adds_at_least_five_hundred_distractors`, `the_size_only_changes_how_many_distractors_are_added`, `there_are_at_least_thirty_lexical_cases_at_any_size`, `the_queried_identifier_appears_in_the_expected_row_and_nowhere_else`, `the_expected_row_uses_a_mention_frame_and_its_siblings_the_queried_frame`, `siblings_carry_identifiers_near_the_queried_one`, `near_identifiers_share_the_prefix_and_keep_the_digits_close`, `a_distractor_reaches_its_groups_median_length_or_chains_three_frames`, `no_distractor_shares_six_words_in_a_row_with_a_base_row`, `there_are_at_least_ten_multi_reference_cases_at_any_size`, `a_multi_reference_key_names_eight_rows_and_only_some_of_them_answer`, `the_rows_of_a_multi_reference_key_cover_different_aspects`, `there_are_enough_high_importance_rows_at_any_size`, `each_high_importance_case_expects_a_high_row_among_low_ones_on_the_same_entity` y `each_low_importance_case_expects_a_low_row_among_high_ones_on_the_same_entity`.

## Golden set de `rag-eval`

### Etiqueta de subconjunto

`RetrievalCase` MUST aceptar una clave opcional `subset` (`golden.rs:80`) con los nueve valores de `CaseSubset`, en snake_case. Si falta, el caso MUST valer `natural`. Una clave desconocida, también una mal escrita como `subsett`, y un valor desconocido MUST seguir siendo un error de parseo.

#### Escenario: golden actual sin etiqueta
- GIVEN el `golden.json` actual, sin `subset`
- THEN todos los casos son `natural`

#### Escenario: etiqueta explícita
- GIVEN un caso con `"subset": "lexical"` (o `"low_importance"`)
- THEN el caso es de ese subconjunto

#### Escenario: clave mal escrita
- GIVEN un caso con la clave `subsett` o el valor `lexcial`
- THEN el parseo falla

**Tests** (`golden.rs`, mod tests): `a_case_without_a_subset_is_natural`, `an_explicit_subset_is_parsed`, `every_subset_name_parses_in_snake_case` (lista los seis primeros valores; `update` y `unanswerable` se parsean en los tests de validación de abajo), `a_misspelled_subset_key_fails_to_parse` y `an_unknown_subset_value_fails_to_parse`.

### Casos `unanswerable`

Un caso `unanswerable` no tiene respuesta en el corpus: lo que se mide es si la búsqueda no devuelve nada.

- Un caso con `subset: "unanswerable"` MUST tener `expected_refs` vacía, y un caso de cualquier otra clase MUST NOT tenerla vacía, sea cual sea su estado (`golden.rs:347-351`). Si no, la validación falla (salida 2).
- En recuperación, el caso lleva `abstained` = el ranking quedó vacío (`crates/clawg-eval/src/bin/rag-eval/main.rs:441`) y va a `retrieval.unanswerable` (`report.rs:245`) antes de mirar su estado, así que también entra uno `known_red` (`main.rs:461`). MUST NOT entrar en `per_case`, R@k, MRR, nDCG, `by_subset`, `by_split`, `similarity` (`main.rs:258`) ni `--follow-up` (`main.rs:754`). `retrieval.abstention` (`report.rs:249`) da la tasa de abstención con su intervalo de Wilson.
- En agent-view, el caso lleva `abstained` = `search_memory` no imprimió líneas (`agent_view/runner.rs:203`), queda fuera de `hit_rate`, de los resúmenes de tokens y de `by_subset`, y `agent_view.abstention` (`agent_view/mod.rs:173`) da la tasa sobre los casos activos.
- Sin casos `unanswerable`, `retrieval.unanswerable`, `retrieval.abstention` y `agent_view.abstention` MUST NOT aparecer.

#### Escenario: abstención correcta
- GIVEN un caso `unanswerable` cuya búsqueda devuelve una lista vacía
- THEN cuenta como abstención correcta y no aparece en R@5

#### Escenario: no se abstiene
- GIVEN un caso `unanswerable` cuya búsqueda devuelve filas
- THEN `abstained` es falso y R@5 global no cambia

#### Escenario: golden mal escrito
- GIVEN un caso `unanswerable` con una esperada, o un caso `natural` sin esperadas
- THEN la validación falla

**Tests:** `an_unanswerable_case_must_expect_nothing`, `only_an_unanswerable_case_may_expect_nothing` (`golden.rs`); `an_unanswerable_case_stays_out_of_the_ranked_metrics_and_reports_abstention` (`main.rs`); `abstention_is_absent_without_unanswerable_cases` (`report.rs`); `an_unanswerable_case_stays_out_of_hit_rate_and_reports_whether_search_abstained` (`agent_view/mod.rs`).

### Casos `update`

Un caso `update` tiene una fila nueva que repite un dato que dicen filas más viejas: la nueva debería salir primero.

- `CorpusRow` MUST aceptar `age_days` opcional (`golden.rs:54-55`, 0 si falta), y ninguna fila MUST tenerla negativa (`golden.rs:315-319`).
- `RetrievalCase` MUST aceptar `stale_refs` opcional (`golden.rs:88-89`). Sólo un caso `update` la puede tener. Ese caso MUST tener exactamente una esperada y `stale_refs` no vacía, dentro de `corpus_refs` y sin la esperada, y cada fila vieja MUST tener `age_days` mayor que la esperada; con edades iguales falla (`validate_update`, `golden.rs:365-388`).
- Al sembrar, `age_days` se pasa a milisegundos redondeados (`DAY_MS`, `seed.rs:89-94`) y se resta de `created_at` (`EvalStore::insert`, `crates/clawg-core/src/eval_api.rs:271-285`). Agent-view siembra por la ruta real de guardado y no lee `age_days`.
- El caso sigue en `per_case` y en R@k, y lleva `fresh_first`: la esperada está en el ranking y ninguna vieja sale antes (`metrics.rs:42-45`). `retrieval.freshness` (`report.rs:252`) da la tasa con su intervalo de Wilson, sobre los casos activos; `--follow-up` no la calcula.

Errores de validación: `E_NO_EXPECTED`, `E_UNANSWERABLE_EXPECTS`, `E_NEGATIVE_AGE`, `E_STALE_OUTSIDE_UPDATE`, `E_UPDATE_SHAPE` y `E_UPDATE_NOT_NEWER` (`golden.rs:237-255`).

#### Escenario: la nueva primero
- GIVEN un caso `update` cuya esperada queda en el puesto 2 y la vieja en el 4
- THEN `fresh_first` es verdadero

#### Escenario: la vieja primero
- GIVEN la vieja en el puesto 1 y la esperada en el 3
- THEN `fresh_first` es falso

#### Escenario: fechas al revés
- GIVEN un caso `update` cuya esperada tiene `age_days` 30 y la vieja 1
- THEN la validación falla

**Tests:** `an_update_case_needs_one_expected_and_older_stale_rows`, `stale_refs_outside_an_update_case_fail`, `a_negative_age_fails` (`golden.rs`); `fresh_first_needs_the_expected_row_before_every_stale_one` (`metrics.rs`); `freshness_counts_only_update_cases` (`report.rs`); `age_days_converts_to_whole_milliseconds` (`seed.rs`); `eval_insert_backdates_created_at` (`eval_api.rs`); `an_update_case_is_scored_and_reports_freshness` (`main.rs`).

### Idioma de la consulta

`RetrievalCase` MUST aceptar una clave opcional `query_lang` (`golden.rs:93`), el idioma en que está escrita la consulta, que no tiene por qué ser el de las filas que espera. Si falta, vale `None`. Se valida sólo como texto, igual que el `lang` de una fila (`golden.rs:50`): no se detecta ni se compara con un catálogo. Una clave mal escrita, como `query_lnag`, MUST seguir siendo un error de parseo. `query_lang` es una anotación del reporte: MUST NOT sembrarse ni embeberse.

La regla con que se etiqueta `docs/eval/golden.json`: el idioma de una consulta o de una fila es el de su prosa; los identificadores y el código no cuentan.

#### Escenario: caso con idioma de consulta
- GIVEN un caso con `"query_lang": "es"`
- THEN el parseo da `Some("es")` para ese caso

#### Escenario: sin la clave
- GIVEN un caso sin `query_lang`
- THEN `query_lang` es `None` y el golden valida igual que antes

#### Escenario: clave mal escrita
- GIVEN un caso con la clave `query_lnag`
- THEN el parseo falla

**Tests** (`golden.rs`): `a_case_may_name_the_language_of_its_query`, `a_case_without_query_lang_has_none` y `a_misspelled_query_lang_key_fails_to_parse`.

### Un golden sin clases nuevas mide igual

Un golden sin `unanswerable`, `update`, `stale_refs`, `age_days` ni `query_lang` MUST producir las mismas métricas y ningún bloque `unanswerable`, `abstention`, `freshness` ni `by_pair`, ni la clave `query_lang` en sus casos. Su `content_sha256` sale de los bytes crudos del archivo (`golden.rs:282`), así que no cambia.

**Tests** (`main.rs`): `a_golden_without_the_new_classes_measures_exactly_as_before`, `a_golden_without_query_lang_measures_exactly_as_before`, y `an_unanswerable_case_stays_out_of_the_ranked_metrics_and_reports_abstention`, que comprueba que sumar un caso `unanswerable` deja `per_case` y `aggregate` idénticos. Con el set real, el ancla de eval-rigor reprodujo el `content_sha256` y todas las métricas de la anterior ([Ancla de regresión](#ancla-de-regresión)).

## Reporte de `rag-eval`

### Métricas por subconjunto

El reporte de recuperación MUST incluir `by_subset` (`report.rs:232`): un bloque por subconjunto presente, con `n_cases`, el mismo `Aggregate` que el global y sus `hits`, junto a `by_lang`. Se calcula sólo sobre los casos activos (`aggregate_by_subset`, `crates/clawg-eval/src/bin/rag-eval/report.rs:626`, que `main.rs` llama con `per_case`), así que los `known_red` y los `unanswerable` MUST NOT entrar. Los bloques van ordenados por el nombre serializado, para que dos corridas del mismo set den JSON comparable byte a byte.

Un resultado previo sin `by_subset`, o con casos sin `subset`, MUST seguir leyéndose (los casos sin etiqueta vuelven como `natural`) y comparándose con `--diff`.

#### Escenario: dos subconjuntos
- GIVEN casos `natural` y `lexical`
- THEN hay un bloque por cada uno, con R@5 y MRR calculados sólo sobre sus casos

#### Escenario: sólo natural
- GIVEN un golden sin casos etiquetados
- THEN hay un único bloque `natural` con las mismas cifras que el agregado global

**Tests** (`report.rs`, mod tests): `aggregate_by_subset_scores_each_subset_on_its_own_cases_only`, `with_only_natural_cases_the_single_bucket_equals_the_global_aggregate`, `a_results_file_without_by_subset_still_reads_and_diffs` y `a_case_result_without_a_subset_reads_back_as_natural`.

### Aciertos estrictos y parciales

El reporte de recuperación MUST incluir `hits` (`report.rs:220`): para k = 1, 5 y 10, los aciertos estrictos y los parciales, cada uno como `Rate` (`report.rs:505`: `hits`, `n_cases`, `rate`, `lo`, `hi`) con su intervalo de Wilson. Va en el bloque global y en cada bloque de `by_lang`, `by_subset` y `by_split`. `aggregate` MUST NOT cambiar: R@k sigue siendo la fracción de esperadas encontradas. La consola MUST mostrar `hits@5 strict k/n = r [lo, hi]  partial k/n = r [lo, hi]` (`format_hit`, `report.rs:646`).

#### Escenario: dos esperadas, una encontrada
- GIVEN un caso con dos esperadas y una sola en el top 5
- THEN cuenta 0 como acierto estricto en 5 y 1 como parcial, y su R@5 sigue siendo 0,5

**Tests** (`report.rs`): `a_case_with_one_of_two_expected_rows_is_a_partial_but_not_a_strict_hit`, `hits_carry_the_wilson_interval_of_their_count`, `every_split_block_carries_its_hits`.

### Tamaño de efecto mínimo en la procedencia

`GoldenSetProvenance` MUST incluir `min_one_way_cases` (`report.rs:301`), y su nota MUST terminar con `a paired comparison needs at least {m} cases moving one way ({p} points of {n})` (`report.rs:327-329`), donde `n` es el total de casos del golden (también los `known_red` y los `unanswerable`) y `p` = 100·m/n. Con `n` = 0 la nota omite el paréntesis. `provisional` MUST NOT cambiar.

#### Escenario: el set de 46
- GIVEN un golden de 46 casos y 28 pares
- THEN `min_one_way_cases` es 6 y la nota dice «13.0 points of 46»

**Test** (`report.rs`): `the_note_says_how_many_one_way_cases_a_conclusion_needs`.

### Partición calibración/prueba

Cada caso MUST pertenecer a `calibration` o a `test` según `split_of(query)` (`report.rs:180`): los primeros 16 dígitos hex del sha256 de la consulta, leídos como `u64`, módulo 10, son `calibration` si dan menos de `CALIBRATION_BUCKETS` = 7 (`report.rs:175`). La asignación MUST NOT depender de los otros casos ni de su orden, y no usa semilla. El reporte MUST incluir `by_split` (`report.rs:236`), un bloque por partición presente con `n_cases`, `aggregate` y `hits`, calibración primero, calculado sobre `per_case`. La consola lo encabeza con `retrieval by split (choose on calibration, report test):`. `similarity` y `agent_view` no tienen `by_split`.

#### Escenario: agregar casos
- GIVEN 40 consultas y su partición
- WHEN se agregan 20 más
- THEN ninguna de las 40 cambia de lado

#### Escenario: proporción
- GIVEN 1.000 consultas distintas
- THEN entre el 65 % y el 75 % son `calibration`

**Tests** (`report.rs`): `split_of_is_stable_when_cases_are_added`, `about_seventy_percent_of_queries_calibrate`, `aggregate_by_split_scores_each_split_on_its_own_cases`.

### Métricas por pareja

`by_lang` reparte un caso sólo por el idioma de sus filas, así que una consulta en español sobre una fila en inglés cae junto a una en inglés. La pareja las separa.

`CaseResult` MUST llevar `query_lang` (`report.rs:81`), copiado del caso junto a `lang` en `retrieval.per_case` (`main.rs:454`; con `--follow-up`, `main.rs:870`) y en `similarity.per_case` (`main.rs:1153`). Un caso sin `query_lang` no escribe la clave, y un archivo sin ella se lee con `None`. `pair_of` (`report.rs:142`) da la pareja sólo si están los dos idiomas.

`retrieval` y `similarity` MUST incluir `by_pair` (`report.rs:229`, `:384`): un bloque por pareja presente, con `query_lang`, `lang`, `n_cases`, el mismo `Aggregate` que el global y sus `hits`, calculado sobre los mismos casos que el agregado de su bloque, así que los `known_red` y los `unanswerable` no entran (`aggregate_by_pair`, `report.rs:604`, llamado en `report.rs:491` y `main.rs:1196`). Los bloques van ordenados por `(query_lang, lang)`, para que dos corridas del mismo set den JSON comparable byte a byte. Un caso sin pareja MUST NOT aparecer en ningún bloque y MUST seguir contando en `aggregate`, `hits`, `by_lang`, `by_subset` y `by_split`: por eso los `n_cases` de `by_pair` pueden no sumar `per_case`. Si ningún caso tiene pareja, `by_pair` MUST NOT aparecer en el JSON. La consola imprime, bajo `retrieval by query>row language pair:` y `similarity (pure cosine) by query>row language pair:`, una fila por pareja con `n`, R@1, R@5, R@10, MRR y nDCG@10 (`format_pair_table`, `report.rs:670`; `report.rs:882-889`).

En agent-view, `CaseView` MUST llevar `query_lang` y `row_lang` (`agent_view/mod.rs:91`, `:94`), copiados del caso y de `case_lang` (`agent_view/runner.rs:204-205`), y `AgentViewResults` MUST incluir `by_pair` (`agent_view/mod.rs:169`): un `SubsetSummary` por pareja, con clave `consulta>fila`, sobre los mismos casos que `by_subset`, activos y no `unanswerable` (`agent_view/mod.rs:391-396`). El resumen de consola suma una línea por pareja (`agent_view/mod.rs:306-311`). Sin parejas, `by_pair` no aparece, y un resultado sin `query_lang` ni `row_lang` se sigue leyendo.

#### Escenario: dos parejas por el idioma de la consulta
- GIVEN dos casos con las mismas filas esperadas en `en`, uno con `query_lang` `es` y otro con `en`
- THEN hay dos bloques, `en>en` y `es>en`, y cada uno agrega sólo su caso

#### Escenario: sin pareja pero con agregado
- GIVEN un caso sin `query_lang` y otro con filas esperadas sin `lang`
- THEN ninguno aparece en `by_pair`, y los dos cuentan en `aggregate`

#### Escenario: casos activos de agent-view por pareja
- GIVEN tres casos activos, dos `es>en` y uno `en>en`, un `known_red` `es>en` y un `unanswerable` `es>en`
- THEN `by_pair` tiene `es>en` con `n_cases` 2 y `en>en` con 1

**Tests:** `pair_of_needs_both_languages`, `a_case_result_without_query_lang_neither_writes_nor_requires_it`, `two_cases_differing_only_in_query_lang_fall_in_different_pairs`, `a_case_missing_either_language_has_no_pair_but_counts_in_the_aggregate`, `by_pair_is_absent_from_the_json_when_no_case_has_a_pair`, `the_console_lists_one_row_per_pair` y `a_results_file_without_by_pair_still_reads_and_diffs` (`report.rs`); `the_query_language_reaches_the_retrieval_and_similarity_cases`, `similarity_by_pair_scores_each_pair_on_its_own_cases` y `an_agent_view_run_labels_each_case_with_its_pair` (`main.rs`); `build_results_splits_active_cases_by_pair`, `agent_view_pairs_leave_out_known_red_and_unanswerable` y `a_case_view_without_languages_reads_back_and_writes_none` (`agent_view/mod.rs`).

### Tests de resultados autocontenidos

Ningún test de `report.rs` ni de `diff.rs` MUST leer un archivo bajo `docs/eval/`: usan fixtures en el código (`reference_value`, `diff.rs:542`) o un directorio temporal.

**Tests:** `a_results_file_without_the_block_still_diffs_against_one_with_it` (`report.rs:1515`); `self_diff_is_a_no_op`, `diff_isolates_similarity_from_ranked_movement` y `diff_files_reads_both_paths_and_produces_the_same_result_as_diff_values` (`diff.rs`).

### Intrusos por subconjunto en el audit

Con `--audit`, el reporte MUST incluir `top_intruders` (`audit.rs:101`): para cada subconjunto, el intruso y la fracción de casos activos del subconjunto en que aparece (`top_intruders`, `audit.rs:326`). Una fila esperada de un caso MUST NOT contar como intrusa en ese caso, aunque sí puede serlo en otro. Un subconjunto sin intrusos no aparece. La métrica se reporta y MUST NOT cambiar el veredicto del audit.

#### Escenario: un intruso repetido
- GIVEN 4 casos `natural` y una fila `s-dis-0001` en el top-5 de 2 de ellos sin ser esperada
- WHEN se audita
- THEN el bloque `natural` nombra `s-dis-0001` con fracción 0,5

#### Escenario: la esperada no es intrusa
- GIVEN un caso cuya fila esperada está en el puesto 1
- THEN esa fila no cuenta como intrusa en ese caso

**Tests:** `a_row_in_the_top_five_of_half_the_cases_is_the_subsets_intruder`, `the_expected_row_is_never_its_own_cases_intruder`, `a_row_expected_by_one_case_still_intrudes_on_another` y `the_audit_carries_the_intruders_without_changing_the_verdict` (`audit.rs`, mod tests); `the_audit_names_an_intruder_for_every_generated_subset` (`synth_roundtrip.rs`).

## El store de una corrida

Una corrida siembra el corpus en un store nuevo del temporal del sistema (`unique_store_path`, `seed.rs`). MUST borrarlo al terminar, salga bien o mal, después de cerrar su conexión: en Windows un archivo abierto no se puede borrar.

`--keep-store` MUST dejar el store en disco e imprimir su ruta, para abrir la base detrás de un número. Junto a `--background`, `--agent-view` o `--docs`, que siempre borran el suyo, es un error de uso (salida 1). `--docs` cierra su índice antes de borrarlo.

Los tests de `rag-eval` escriben en rutas que se borran cuando el test termina, pase o falle (`TempPath`, `test_temp.rs`). `CLAWG_KEEP_TEST_FILES` las conserva y nombra cada una por stderr.

**Tests:** `keep_store_parses` y `keep_store_with_a_mode_that_always_removes_its_store_is_a_usage_error` (`cli.rs`); `a_run_removes_the_store_it_seeded`, `a_run_that_fails_after_seeding_removes_its_store_too` y `keep_store_leaves_the_seeded_store_on_disk` (`main.rs`); `a_docs_run_removes_its_index` (`docs.rs`); `a_temp_path_is_removed_when_its_test_passes`, `a_temp_path_is_removed_when_its_test_panics` y `a_kept_temp_path_stays` (`test_temp.rs`).

## Comparar dos corridas (`--diff`)

```
rag-eval --diff <a.json> <b.json> [--fail-on-regression]
```

### Estadística

`stats.rs` MUST dar funciones puras y totales:

- `mcnemar_exact(better, worse)` (`stats.rs:13`): el p exacto, sumado en logaritmos para que miles de casos no lo lleven a 0, y nunca mayor que 1. Es simétrica, y `(0, 0)` da 1.
- `min_one_way_significant()` (`stats.rs:53`): la menor cantidad de casos que, moviéndose todos en una dirección, llega a p < `ALPHA` = 0,05 (`stats.rs:49`). No depende del tamaño del set, porque sólo cuentan los casos que se movieron, y da 6: `(0, 6)` da 0,03125 y `(0, 5)`, 0,0625.
- `more_one_way_significant(lead, against)` (`stats.rs:61`): la menor cantidad de casos más que, moviéndose todos como los `lead` y con los `against` que se movieron en contra contados, llega a p < `ALPHA`; 0 si ya llega. `min_one_way_significant()` es `more_one_way_significant(0, 0)`. `(10, 3)` da 2, porque `(12, 3)` da 0,035 y `(11, 3)` 0,057, y `(3, 3)` da 9.
- `wilson(k, n)` (`stats.rs:35`): el intervalo de Wilson al 95 % (`Z_95` = 1,959963985, `stats.rs:29`). `wilson(0, 0)` da 0 a 1.
- `paired_bootstrap_ci(deltas, resamples, seed)` (`stats.rs:74`): la media de las diferencias por caso y su intervalo percentil al 95 %, con `BOOTSTRAP_RESAMPLES` = 10.000 remuestreos con reposición (`stats.rs:65`) y la semilla fija `BOOTSTRAP_SEED` (`stats.rs:68`) sobre el mismo SplitMix64 de `golden-mine` (`stats.rs:94-110`), así que los mismos dos archivos dan siempre el mismo intervalo. Sin diferencias da `(0, 0, 0)`.

#### Escenario: valores conocidos
- WHEN se calcula `wilson(36, 46)`
- THEN da 0,644 a 0,877 (±0,001)
- AND `wilson(0, 10)` tiene límite superior 0,278
- AND `mcnemar_exact(0, 6)` = 0,03125, `(0, 5)` = 0,0625, `(1, 8)` = 0,0391 y `(1, 7)` = 0,0703

#### Escenario: bootstrap
- GIVEN la misma lista de diferencias y la misma semilla
- THEN dos llamadas dan el mismo intervalo
- AND diferencias todas 0 dan `(0, 0, 0)`, y diferencias todas positivas dan un límite inferior mayor que 0

**Tests** (`stats.rs`): `wilson_matches_known_intervals`, `wilson_of_no_cases_is_the_whole_range`, `mcnemar_exact_matches_known_p_values`, `mcnemar_exact_is_symmetric_and_never_above_one`, `mcnemar_exact_stays_finite_for_thousands_of_cases`, `bootstrap_is_deterministic_for_a_seed`, `bootstrap_of_zero_differences_is_zero`, `bootstrap_of_positive_differences_excludes_zero`, `six_cases_one_way_is_the_smallest_significant_count`, `the_cases_still_needed_count_the_ones_that_moved_against`, `splitmix_matches_the_golden_mine_sequence`.

### Qué compara

`--diff` une los casos de los dos archivos por `query` y MUST informar, por cada métrica, `better`, `worse`, `net` y el p exacto (`MetricDiff`, `diff.rs:26`; `p_value`, `diff.rs:39`):

- **`retrieval` y `similarity`:** R@1, R@5, R@10, MRR y nDCG@10. MRR y nDCG@10 llevan además la diferencia media (segundo menos primero) con su intervalo bootstrap, en los dos bloques (`diff_block`, `diff.rs:339`).
- **`agent_view`**, cuando los dos archivos tienen `agent_view.per_case`, sólo sobre casos activos (`diff_agent_view`, `diff.rs:287`): `search.found`, `context.found`, `search.tokens` y `context.tokens`. En tokens, menos es mejor, pero la media del intervalo es el cambio crudo, así que una media negativa es una mejora. Los tokens incluyen los casos `unanswerable`. Un caso cuenta como `unanswerable` si lo es en cualquiera de los dos archivos, y la fila `search.abstain` se imprime sólo si alguno se movió.
- **Abstención**, cuando los dos tienen `retrieval.unanswerable` (`diff_abstention`, `diff.rs:274`): abstenerse en el segundo es mejor.
- **Frescura**, cuando algún caso unido tiene `fresh_first` en los dos (`diff_freshness`, `diff.rs:247`).
- **Por pareja**, cuando algún caso unido tiene la misma pareja en los dos archivos ([Corte por pareja](#corte-por-pareja)).

Si a uno de los dos archivos le falta un bloque, ese bloque MUST NOT aparecer y el diff MUST NOT fallar.

Una fila se imprime como `{métrica}  {better}  {worse}  {net}  {p}`, seguida de `mean {media} [{lo}, {hi}]` en las que llevan intervalo (`metric_line`, `diff.rs:527-533`). Con cero casos unidos, el intervalo se imprime igual, en cero.

### Veredicto

Al final, bajo `primary:`, MUST imprimirse siempre la línea de `retrieval recall@5`, haya o no casos de recuperación en los archivos, y la de `agent_view search.found` cuando existe el bloque (`render`, `diff.rs:475-479`). El texto sale de `verdict` (`diff.rs:55`):

- con p < 0,05: `{nombre}: distinguishable, better|worse (p = {p}, {b} better / {w} worse)`;
- si no, sin casos movidos en contra: `{nombre}: not distinguishable with {movidos} case(s) moving (p = {p}); a conclusion needs at least 6 cases moving one way`;
- si no, con `c` casos movidos en contra (`still_needed`, `diff.rs:70`): `{nombre}: not distinguishable with {movidos} case(s) moving (p = {p}); {c} moved better|worse|each way, so a conclusion needs at least {k} more case(s) moving worse|better|one way`, donde `k` es `more_one_way_significant` de los dos lados: los casos netos más que hacen falta del lado que va adelante. Con 3 mejores y 10 peores (p = 0,0923) la línea pide 2 más hacia peor, no 6.

El texto MUST NOT decir que no hay diferencia, ni que las corridas son iguales.

#### Escenario: archivo contra sí mismo
- GIVEN un archivo de resultados
- WHEN se compara consigo mismo
- THEN cada métrica da 0/0/0 y p = 1

#### Escenario: seis casos mejoran
- GIVEN dos archivos donde R@5 mejora en 6 casos y no empeora en ninguno
- THEN `recall@5` informa p = 0,03125 y la línea primaria dice «distinguishable»

#### Escenario: un caso mejora
- GIVEN dos archivos donde R@5 mejora en 1 caso
- THEN p = 1 y la línea primaria dice «not distinguishable» y nombra los 6 casos

#### Escenario: casos en las dos direcciones
- GIVEN dos archivos donde R@5 mejora en 3 casos y empeora en 10
- THEN p = 0,0923 y la línea primaria dice «not distinguishable», que 3 se movieron hacia mejor y que hacen falta al menos 2 casos más hacia peor
- AND con 3 y 3 pide 9 más en una dirección

#### Escenario: `found` cambia
- GIVEN dos archivos de agent-view iguales salvo un caso con `search.found` de `false` a `true`
- THEN `search.found` informa 1 mejor, 0 peores

#### Escenario: menos tokens
- GIVEN un caso cuya búsqueda cuesta 100 tokens en el primero y 80 en el segundo
- THEN `search.tokens` lo cuenta como mejor

#### Escenario: un archivo viejo
- GIVEN un archivo sin `agent_view` y otro con el bloque
- THEN el diff no falla y no imprime el bloque

**Tests** (`diff.rs`): `self_diff_is_a_no_op`, `six_one_way_improvements_are_significant`, `one_improvement_is_not_distinguishable_and_says_how_many_are_needed`, `a_movement_both_ways_says_how_many_more_cases_one_way_are_needed`, `a_continuous_metric_carries_a_bootstrap_interval`, `the_verdict_never_says_there_is_no_difference`, `a_found_flip_in_agent_view_shows_up`, `fewer_tokens_count_as_better`, `agent_view_joins_on_query_and_skips_known_red`, `a_file_without_agent_view_diffs_without_the_block`, `abstention_is_diffed_when_both_files_have_it` y `freshness_is_diffed_when_both_files_have_update_cases`.

### Corte por pareja

Un cambio que toca la recuperación entre idiomas se lee acá. `--diff` MUST cortar `retrieval`, `similarity` y `agent_view` por pareja (`cut_by_pair`, `diff.rs:391`), con las mismas filas que el bloque global, calculadas sólo sobre los casos unidos que tienen la misma pareja en los dos archivos: las cinco métricas de `diff_block` en `retrieval` y `similarity` (`diff.rs:239-240`), y en `agent_view` sólo `search.found` y `context.found`, sobre los casos activos y con fila que encontrar (`diff.rs:312`). Sin tokens: un intervalo bootstrap sobre los pocos casos de una pareja no dice nada. La pareja de cada archivo sale de su propio `per_case` (`query_lang` y `lang`, o `row_lang` en agent-view), nunca de su `by_pair`, así que un archivo viejo se compara igual. Los bloques van ordenados por pareja.

Dos clases de caso unido MUST NOT entrar en ninguna pareja y se cuentan aparte, por bloque (`PairCut`, `diff.rs:96-104`):

- **la pareja difiere:** tiene pareja en los dos archivos, y no es la misma;
- **pareja en un solo archivo:** tiene pareja en uno y ninguna en el otro, como al comparar un archivo sin `query_lang` con uno que lo tiene.

Un caso sin pareja en ninguno de los dos archivos no se cuenta en ninguna parte. Las filas globales MUST NOT cambiar: el corte no quita ni suma casos a `diff_block` ni a `diff_agent_view`.

Tras las filas globales de cada bloque, la salida imprime `    pair differs between the files: {k} case(s), counted in no pair` y `    pair in one file only: {k} case(s), counted in no pair` cuando son mayores que 0 (`pairs_left_out`, `diff.rs:510`), y después, por pareja, `  {bloque} by pair {consulta}>{fila} ({n} joined):` con sus filas (`render_block`, `diff.rs:487`; agent-view en `diff.rs:460-465`).

Las filas por pareja son informativas: MUST NOT entrar en `primary:` ni en `regressed` (`diff.rs:46-49`), que siguen mirando sólo R@5 de `retrieval` y `search.found` de `agent_view` globales. Una regresión dentro de una pareja, por grande que sea, nunca hace salir con 6.

#### Escenario: seis casos mejoran en una pareja
- GIVEN dos archivos con 19 casos `es>en` donde R@5 mejora en 6 y no empeora en ninguno
- THEN el bloque `es>en` de `retrieval` informa `recall@5` 6 mejores, 0 peores y p = 0,03125

#### Escenario: la pareja cambió entre archivos
- GIVEN un caso `es>en` en el primer archivo y `en>en` en el segundo
- THEN no entra ni en `es>en` ni en `en>en`, y el conteo «pair differs» da 1

#### Escenario: archivo sin parejas contra uno con parejas
- GIVEN un archivo sin `query_lang` y otro, del mismo set, con `query_lang` en sus 46 casos
- THEN el diff no falla, no hay bloques de pareja y «pair in one file only» da 46 en `retrieval`

#### Escenario: regresión sólo en una pareja
- GIVEN 20 casos `es>en` que pierden R@5 y 20 `es>es` que lo ganan
- THEN el bloque `es>en` informa 20 peores con p < 0,05
- AND `--fail-on-regression` sale con 0 y `primary:` queda igual que sin parejas

**Tests:** `a_pair_block_joins_only_the_cases_with_that_pair`, `six_improvements_in_one_pair_are_significant_there_only`, `a_case_whose_pair_differs_between_the_files_is_reported_apart`, `a_case_with_a_pair_in_one_file_only_is_reported_apart`, `a_case_without_a_pair_in_either_file_is_counted_nowhere`, `similarity_has_its_own_pair_blocks`, `agent_view_pairs_use_only_active_cases`, `the_global_rows_do_not_change_when_pairs_are_present`, `a_file_without_pairs_diffs_against_one_with_them`, `two_files_without_pairs_have_no_pair_block`, `a_regression_inside_a_pair_never_fails` y `the_primary_lines_ignore_the_pair_blocks` (`diff.rs`); `diff_exits_zero_when_only_a_pair_regresses` (`main.rs`); `the_diff_help_describes_the_pair_cut` (`cli.rs`, sobre `HELP_TEXT`, que lo describe en `cli.rs:175-178`).

### `--fail-on-regression`

Con `--diff` y `--fail-on-regression`, antes o después de `--diff`, `rag-eval` MUST salir con 6 (`EXIT_REGRESSION`, `main.rs:58`) si una métrica primaria presente empeora (`worse > better`) con p < 0,05 (`regressed`, `diff.rs:46-49`), e imprimir por stderr `a primary metric got worse with p < 0.05`. Si no, sale con 0. Sin el flag MUST salir con 0. Las métricas informativas nunca cuentan: probarlas todas haría probable una falsa alarma.

El flag MUST NOT aceptarse sin `--diff`: es un error de uso, que sale con 1. Si además falta el modo, el error que se informa es el de falta de modo (`cli.rs:371`). Lo que venga después de `--diff a b`, salvo el flag, se ignora.

#### Escenario: regresión significativa
- GIVEN 6 casos que pierden R@5 y ninguno que gana
- THEN la salida es 6

#### Escenario: regresión chica
- GIVEN 5 casos que pierden R@5
- THEN la salida es 0

**Tests:** `a_significant_primary_regression_fails`, `five_lost_cases_do_not_fail`, `an_informative_regression_never_fails` (`diff.rs`); `fail_on_regression_parses_on_either_side_of_diff`, `fail_on_regression_without_diff_is_an_error` (`cli.rs`); `diff_exits_six_on_a_significant_regression_only_with_the_flag` (`main.rs`).

## Brazo sólo léxico (`--lexical-only`)

```
rag-eval (--fake | --real) --lexical-only [--sweep-common-ratio <r>]... [--tag <slug>]
```

`--lexical-only` MUST ordenar cada caso por el canal léxico solo: la misma consulta FTS5 y el mismo orden `bm25` que la búsqueda completa (`lexical_candidates`, `crates/clawg-core/src/memory/retrieval/search.rs`), con la consulta tal cual, sin vectores ni puntaje, y hasta 10 filas (`EvalStore::lexical_search`, `crates/clawg-core/src/eval_api.rs`). Deja fuera los términos comunes con el umbral del punto (`common_term_ratio`, ver la [spec `retrieval`](../retrieval/spec.md#el-canal-léxico-de-memorias-deja-fuera-los-términos-comunes)): el valor por defecto, o cada `--sweep-common-ratio`. Si FTS falla, el caso queda sin filas, sin aviso.

El resultado MUST llevar el tag `lexical-only` (`LEXICAL_ONLY_SLUG`, `main.rs`), y con `--tag X`, `X-lexical-only`, en un archivo que `--diff` compara con cualquier otro. Con `--sweep-common-ratio r` el tag MUST ser `lexical-only_common<r>`, uno por valor (`arm_slug`). El índice de un barrido del brazo MUST llamarse `<fecha>-<modo>[-X]-sweep-lexical-only.json` y llevar `"arm": "lexical-only"`, con el tag de la corrida aparte (`sweep_index_filename`, `report.rs`): el brazo va después de `sweep`, donde ningún tag llega, así que el índice de un barrido completo, que no cambia, termina en `-sweep.json` aunque su tag sea `lexical-only`. `similarity` se sigue calculando. El flag MUST NOT combinarse con `--agent-view`, `--follow-up`, `--docs`, los otros barridos ni `--fts-tokenizer` (`cli.rs`). Con `--audit` sí se puede.

#### Escenario: umbral de términos comunes
- GIVEN `--lexical-only --sweep-common-ratio 0.1`
- THEN cada caso se ordena con el canal que deja fuera los términos de más del 10 % de las filas, salvo un caso cuyos términos pasan todos el 10 %, que busca con la expresión de siempre, y el archivo lleva el tag `lexical-only_common0.10`

#### Escenario: palabra exacta
- GIVEN dos filas, una con la palabra `zanzibar` y otra sin ella pero con un vector más cercano
- WHEN se busca `zanzibar` con `--lexical-only`
- THEN sólo aparece la fila con la palabra

**Tests:** `lexical_search_ranks_by_bm25_without_vectors` (`eval_api.rs`); `lexical_only_conflicts_with_the_other_arms` y `lexical_only_takes_the_common_ratio_sweep` (`cli.rs`); `a_lexical_only_run_writes_a_tagged_file_that_diffs`, `a_lexical_only_arm_carries_its_common_ratio_in_its_tag` (`main.rs`); `a_sweep_arm_is_named_apart_from_any_tag` (`report.rs`).

## Nombres de los barridos de peso y umbral, y el tokenizer trigram

Cada punto de `--sweep-bm25-weight w` y `--sweep-common-ratio r` MUST nombrar su archivo con `bm25w<w>` y `common<r>` con dos decimales, como siempre, salvo cuando dos decimales nombrarían también otro valor: entonces con la más corta de su forma decimal y su forma con exponente, que se leen las dos como el mismo valor (`0.101` y `0.102`, no los dos `0.10`; `1e-10`, no diez ceros; `axis_value`, `main.rs`).

`--fts-tokenizer trigram` MUST rechazar un `--sweep-common-ratio` menor que 1 (`TrigramWithCommonRatio`, `cli.rs`), y cada punto de una corrida sobre trigram MUST buscar con un umbral de 1, que el `scoring_config` del resultado registra (`keep_every_term_under_trigram`): el filtro de términos comunes cuenta palabras enteras y un índice trigram sólo guarda trozos de tres letras.

**Tests:** `close_weights_and_ratios_name_different_files`, `a_tiny_axis_value_is_named_short_and_reads_back` y `a_trigram_run_keeps_every_term` (`main.rs`); `trigram_refuses_a_common_ratio_under_one` (`cli.rs`).

## Todas las esperadas en agent-view

Cada `ToolStats` de `rag-eval --agent-view` MUST llevar `all_hit_rate`: la parte de los casos cuyos `found_refs` son todas sus `expected_refs`. `hit_rate` cuenta un caso con al menos una esperada vista; `all_hit_rate` lo cuenta sólo si están todas. Un resultado sin el campo MUST seguir leyéndose (`#[serde(default)]`), y la consola lo imprime junto al `hit rate` por subconjunto.

#### Escenario: un caso con dos esperadas y una vista
- GIVEN un caso con `expected_refs = [a, b]` y `found_refs = [a]`
- THEN cuenta para `hit_rate` y no para `all_hit_rate`

**Tests** (`crates/clawg-eval/src/bin/rag-eval/agent_view/mod.rs`): `all_hit_rate_counts_only_cases_that_showed_every_expected_row`; (`agent_view/stats.rs`): `a_summary_without_all_hit_rate_still_reads`.

## Subconjunto `long`

Mide si la respuesta que cae dentro de un save largo llega al agente. Viene de [long-save-context](../../changes/archive/2026-10-14-long-save-context/proposal.md), R9 de esa spec.

### Generador del subconjunto `long`

`golden-mine synth` MUST agregar, después de todo lo que agrega hoy y sin cambiar nada de eso (`long_saves`, `crates/clawg-eval/src/bin/golden-mine/synth/mod.rs:421`, llamado al final de `generate`), 12 casos `long` (6 en inglés y 6 en español):

- cada caso tiene una fila propia de al menos 3 pedazos, medidos sin tokenizer contra el tope con el que se definió el subconjunto y no contra el de producción: el generador alarga la fila hasta `LONG_MIN_PIECES` = 4 pedazos de `LONG_PIECE_TOKENS` = 424 tokens (`synth/mod.rs:35-39`), cortada con el solapamiento de un chunk (64) por `eval_api::fallback_pieces(text, max_tokens)` (`crates/clawg-core/src/eval_api.rs:69`). Así el tope de producción ([`specs/pieces`](../pieces/spec.md), R2) se puede mover sin mover el set que lo mide: base y punta miden las mismas filas, y el hecho queda a dos tercios del texto;
- la fila nombra la clave del caso sólo en su primera oración, y el dato que responde la consulta (`answer`) aparece una sola vez, después del primer tercio del texto;
- el relleno (`templates::long_filler`, `synth/templates.rs:284`) no nombra la clave y no repite una secuencia de 6 palabras de una fila de la base. Entre dos filas `long` lo que se exige es que no compartan ningún pedazo: el dedup los absorbería y el caso mediría otra cosa. Las filas `long` salen de las mismas plantillas, así que entre ellas sí pueden repetirse frases cortas;
- el caso lleva `answer`: el dato tal como aparece en la fila.

Con la misma base y la misma semilla, las filas y casos que el generador agrega hoy MUST salir idénticos. Como el archivo crece, el set de la semilla 7 pasa de 1.028 filas y 112 casos a 1.040 filas y 124 casos, y su sha256 cambia.

`RetrievalCase` MUST aceptar `answer` opcional (`golden.rs:85`), y `CaseSubset` el valor `long` (`golden.rs:105`). Un golden sin esas claves MUST parsear igual que antes.

#### Escenario: el dato después del corte
- GIVEN un caso `long` con clave `amber-falcon` y `answer` `"retry budget of 7 attempts"`
- THEN su fila nombra `amber-falcon` sólo en la primera oración, `retry budget of 7 attempts` aparece una vez después del primer tercio, y la fila se parte en 3 pedazos o más

**Tests:** `there_are_twelve_long_cases_at_any_size`, `a_long_row_names_its_key_only_in_its_first_sentence`, `the_answer_appears_once_after_the_first_third`, `a_long_row_splits_into_at_least_three_pieces`, `adding_long_cases_leaves_the_rest_of_the_set_unchanged` y `long_rows_do_not_depend_on_the_piece_cap` (fija el digest de las 12 filas `long` de la base de los tests con `--seed 7`) (`synth/mod.rs`); `a_long_case_writes_its_subset_and_answer` (`synth/golden.rs`); `an_answer_and_the_long_subset_parse` (`rag-eval/golden.rs`).

### Métricas de agent-view para `answer`

`rag-eval --agent-view` MUST reportar, para los casos con `answer` (`crates/clawg-eval/src/bin/rag-eval/agent_view/mod.rs`, `AnswerStats`):

- **respuesta visible:** el texto que devolvió la herramienta contiene `answer`, comparado con los espacios normalizados (`normalize`, `agent_view/matcher.rs:22`);
- **respuesta alcanzable** (sólo `search_memory`): visible, o visible en el save que devuelve `GET /v1/memories/memory/{id}/save` para la primera línea que carga la fila esperada. Contra un daemon sin esa ruta, alcanzable es igual a visible;
- **pedazos repetidos:** cuántas respuestas de `search_memory` muestran dos líneas del mismo save (dos líneas con el mismo id, o con filas del mismo caso);
- **por subconjunto:** las métricas de agent-view separadas por `subset` (`by_subset`, `SubsetSummary`), así cada subconjunto se compara por separado.

`SearchLine` (`agent_view/parse.rs:13`) lleva el `id` de la línea que imprimió la herramienta.

**Tests:** `the_answer_counts_only_when_its_text_is_visible`, `a_read_save_makes_a_hidden_answer_reachable`, `a_line_repeating_an_earlier_lines_row_is_counted` y `build_results_splits_active_cases_by_subset_with_their_answers` (`agent_view/mod.rs`); `a_case_that_names_its_answer_reports_whether_the_answer_reached_the_agent` (`agent_view/runner.rs`).

### Criterio de la medición `long`

Medido con `rag-eval --real --agent-view` sobre el set de la semilla 7 generado por la punta (base `db0c6a1`, punta `f060593`). Detalle en el [`verify.md` archivado](../../changes/archive/2026-10-14-long-save-context/verify.md#u2-u3-y-u4).

| # | Condición | Resultado medido |
|---|---|---|
| U1 | `rag-eval --diff` del ancla sin cambios en retrieval | Cumplido (0 mejores, 0 peores) |
| U2 | `long`: `answers.search_reachable` >= 0,75 y al menos 0,25 por encima de la base | **No cumplido**: 0,333 contra 0,000 de la base. Aceptado al archivar |
| U3 | `long`: `repeated_rows` = 0 | Cumplido (0; `natural` baja de 3 a 0) |
| U4 | los otros cinco: ninguna métrica de agent-view baja más de 0,02 | Cumplido |

U2 no se cumple, y se registra tal cual; el umbral no se movió. La respuesta alcanzable sube de 0,000 a 0,333: en 4 de 12 casos el save aparece en `search_memory` (puestos 7 a 9 de 10) y en los 8 restantes queda fuera del top 10. Las filas cortas del set, densas en las palabras del tema, le ganan a un pedazo de hasta 424 tokens. Cuando el save aparece, `read_memory` hace su parte: la respuesta es alcanzable. El límite está en el ranking, que queda como `long-save-ranking` en el [mapa de openspec](../../changes/archive/README.md).

[long-save-ranking](../../changes/archive/2026-10-15-long-save-ranking/proposal.md) lo cierra con pedazos de 96 tokens y un pozo de KNN que cuenta saves ([`specs/pieces`](../pieces/spec.md), R2 y R9). Medido sobre el mismo set de la semilla 7 (sha `98ea356e…`, idéntico con los dos binarios), base `9aa1012` (con el pooling mean y el corte de relevancia de 0,35) y punta `04ab3cd`. Detalle en su [`verify.md` archivado](../../changes/archive/2026-10-15-long-save-ranking/verify.md#u2-y-u3).

| # | Condición | Resultado medido |
|---|---|---|
| U0 | registrar `long` de la base | `search_reachable` 0,833, `search_visible` 0,000, `context_visible` 0,500 |
| U1 | el ancla no empeora | Cumplido (`--diff` vacío; agent-view sin diferencias, caso por caso) |
| U2 | `long`: `search_reachable` ≥ 0,917, `search_visible` ≥ 0,5 y `context_visible` ≥ 0,75 | Cumplido: 1,000, 0,917 y 0,917 |
| U3 | los otros cinco: ninguna métrica de agent-view baja más de 0,02; `repeated_rows` = 0 | Cumplido (ningún hit rate cambia; 0 filas repetidas) |

Queda un caso: `s-long-06` sale primero en `search_memory`, pero con un pedazo que no tiene el hecho. Se alcanza con `read_memory`.

## Barrido de contradicciones

El reporte de `rag-eval` MUST incluir la curva del umbral de contradicción: para cada umbral L2 de `SWEEP` (`crates/clawg-eval/src/bin/rag-eval/metrics.rs:101`: 0,20, 0,25, 0,30, 0,35, 0,40, 0,45 y 0,50), la fracción de pares de contradicción a esa distancia o menos (recall), la de pares no contradictorios (`fpr_no_contradiction`) y la de pares idénticos (`fpr_identical`). Un grupo sin pares MUST dar 0 y no `NaN` (`threshold_curve`). El rango cubre el umbral del detector (`CONTRADICTION_THRESHOLD`, [`specs/disputes`](../disputes/spec.md)) con margen a los dos lados.

**Tests:** `threshold_curve_hand_picked_buckets`, `threshold_curve_empty_buckets_are_zero_not_nan` y `threshold_curve_uses_sweep_constants_in_order` en `crates/clawg-eval/src/bin/rag-eval/metrics.rs`.

## `conflict-eval`: el detector entero

```
conflict-eval (--real | --fake) [--pairs FILE] [--specs DIR | --flow FILE] [--out FILE]
```

El barrido de arriba mide la distancia sola. `conflict-eval` (`crates/clawg-eval/src/bin/conflict-eval/main.rs`) mide el detector entero, con el filtro de tipo, el piso, el colapso por save y el escalamiento ([`specs/disputes`](../disputes/spec.md)): MUST ingerir con el worker de producción (`EvalIngest`) y leer los pares que quedaron (`conflict_pairs`, `crates/clawg-core/src/eval_api.rs:587`).

- **Pares etiquetados** (`crates/clawg-eval/data/conflict-pairs.json`, 110 pares en inglés y español): cada uno se guarda, el viejo y después el nuevo, en una base propia. Su clase dice qué es el nuevo para el viejo (`Class`, `crates/clawg-eval/src/bin/conflict-eval/measure.rs:13`): `contradiction`, `update`, `complement`, `rephrase` o `distinct`. `parse_pairs` (`measure.rs:81`) MUST rechazar un archivo con una clase bajo su mínimo (`Class::minimum`, `measure.rs:41`: 30 para contradicción y distintos, 15 para las demás).
- **Flujo:** una sola base que recibe saves uno tras otro, como un proyecto que acumula memorias. Sin `--flow`, son las oraciones con MUST de `openspec/specs` (más de 200), cada una como `semantic_fact` (`flow_saves`, `main.rs:175`). Con `--flow FILE`, son los saves de un arreglo JSON de `{"content", "memory_type"}`, en su orden, con su tipo (`parse_flow`, `measure.rs:66`): así se mide el store real de un usuario con los tipos con que se guardó.

El reporte MUST dar, por clase y por clase e idioma, la fracción de pares con candidata y la fracción escalada, cada una con su intervalo de Wilson al 95 % (`wilson`, `measure.rs:107`); para el flujo, los saves, las candidatas y los escalados por save, y la fracción de saves con algún par escalado (`flow_report`, `measure.rs:183`). La compuerta (`gate`, `measure.rs:213`) pide menos del 5 % de saves del flujo con un par escalado (`GATE_ESCALATED_PER_SAVE`) y al menos 0,8 de candidatas en la clase contradicción (`GATE_CONTRADICTION_CANDIDATES`, `measure.rs:202-203`). Con `--fake` corre sin el modelo y prueba el circuito, no los números. `--real` necesita el modelo ya descargado en el perfil de datos y sale con 3 si no está.

**Tests:** `wilson_interval_cases`, `labelled_pairs_parse_and_cover_every_class`, `a_class_under_its_minimum_is_refused`, `a_flow_file_is_read_in_order`, `the_flow_counts_saves_that_escalate_once` y `outcomes_group_by_class` (`measure.rs`); `the_arguments_parse`, `without_a_flow_file_the_flow_is_the_spec_sentences_as_facts`, `the_repository_specs_make_a_flow_of_at_least_two_hundred_facts` y `a_fake_run_measures_every_class_and_the_flow` (`main.rs`); `conflict_pairs_reads_the_table` (`eval_api.rs`).

## `revision-eval`: revisiones por clave

```
revision-eval chains (--real | --fake) [--tag SLUG] [--background FILE]
revision-eval store --export FILE [--seed N] (--real | --fake)
revision-eval store --labels FILE [--tag SLUG]
```

`revision-eval` (`crates/clawg-eval/src/bin/revision-eval/`; las rutas sin prefijo de esta sección están ahí) mide qué cambia la clave de tema (`topic_key`, [`specs/ingest`](../ingest/spec.md)). `chains` corre un set versionado de cadenas de versiones, y `store`, el export de un store real. Con `--real` lee el modelo del perfil de datos (`data_dir_from_env`, `main.rs:224`) y sale con 3 si no está en caché. Con `--fake` usa el embedder falso, que no empareja nada: prueba la tubería, no los números, y sólo imprime. Sale con 0 si midió, 1 ante una falla, 2 ante una entrada inválida y 3 sin el modelo (`main.rs:21-24`). Los stores que escribe son temporales: no abre el store de ningún perfil. Las clases y los veredictos son lógica pura, probada sin modelo.

**Términos.** La **clave** de un save es su `topic_key`. Una **cadena** es una lista ordenada de versiones de un mismo tema, y una **transición**, el paso de una versión a la siguiente: una cadena de n versiones tiene n-1. `chains` tiene cinco **brazos**:
- **sin clave**;
- **con clave**;
- `keyed_bare`, el brazo con clave sin los vectores de las versiones viejas;
- `keyed_unindexed`, el brazo con clave con las versiones viejas fuera de todo índice;
- el **control**, que guarda sólo la última versión de cada cadena.

### El set de cadenas

`crates/clawg-eval/data/revision-chains.json` es `{"version": 1, "chains": [...]}`. Cada cadena lleva `id`, `lang` (`es` o `en`), `memory_type`, `topic_key`, `query` y `versions` (2 o 3). Cada versión lleva `content`, `value` (el texto que la distingue de las otras de su cadena) y, salvo la primera, `change`: `value` cambia el valor con la misma redacción, `rewrite` lo reescribe y `extend` suma alcance o motivo. El parseo (`parse_set`, `set.rs:83`) MUST usar `deny_unknown_fields`, MUST validar la clave como un save (`validate_topic_key`, `crates/clawg-core/src/memory/revision/topic.rs:33`) y MUST rechazar, nombrando la cadena por `id`, una `query` que contiene el `value` de alguna versión de su cadena: así ninguna versión gana por una palabra que sólo ella tiene.

El parseo MUST rechazar un set que no llega a estos mínimos, con un error que nombra la clase que falta y cuánto:

- 40 cadenas: 20 `es` y 20 `en`;
- 24 de dos versiones y 16 de tres, que dan 56 transiciones;
- 20 `architectural_decision`, 10 `user_preference` y 10 `semantic_fact`;
- al menos 8 cadenas largas, con alguna versión de más de 480 palabras (`LONG_VERSION_WORDS`, `set.rs:16`). Como cada palabra es al menos un token, esa versión pasa del tope de un pedazo y se parte.

Cada corrida registra la `version` del set y su sha256, que se toma con finales de línea LF: un checkout de Windows con `core.autocrlf` trae el set en CRLF y da el mismo hash.

**Tests:** `the_shipped_chain_set_meets_every_minimum`, `the_set_hash_is_the_same_with_either_line_ending`, `a_set_at_its_minimums_parses`, `a_set_below_a_minimum_names_what_is_missing`, `a_query_that_holds_a_versions_value_is_refused`, `a_chain_with_an_invalid_key_or_unknown_field_fails` y `a_chain_out_of_shape_is_refused` (`set.rs`).

### `chains`: brazos y clases (M1)

`chains` MUST guardar los cinco brazos por el worker de producción, con `EvalIngest::save` (`crates/clawg-core/src/eval_api.rs:608`), cada uno en un store propio bajo el directorio temporal del sistema. Todos guardan antes los mismos distractores, las oraciones con MUST de `openspec/specs` como hechos (`read_distractors`, `run.rs:132`).
- El brazo sin clave guarda cada versión sin clave, y el brazo con clave, con la clave de su cadena. El agente y el proyecto son los mismos en todo el brazo.
- Los dos guardan por rondas: todas las primeras versiones, después todas las segundas, después las terceras. Así, entre dos versiones de un tema se guardan otras memorias (`arm_saves`, `chains.rs:66`).
- `keyed_bare` y `keyed_unindexed` guardan como el brazo con clave. Antes de consultar, `keyed_bare` les quita a las filas `superseded` el vector (`drop_superseded_vectors`, `eval_api.rs:738`). `keyed_unindexed` les quita también el texto de `memory_fts` (`drop_superseded_text`, `eval_api.rs:768`), con la sentencia `'delete'` de los triggers de `V8__memory_fts.sql`.
- El control guarda sólo la última versión de cada cadena, con su clave y en la ronda en que la guarda el brazo con clave.

Con `--background FILE`, cada brazo guarda primero, por el worker, la historia de un store real: los saves de un `clawg export` que una reproducción deja como estaban (sin los borrados ni los reemplazados por veredicto), en el orden en que se hicieron, bajo el agente y el proyecto del brazo, con el tipo y la importancia que tenían y con su clave detrás de `bg/` (`background`, `store.rs`). Así ningún save del fondo revisa una cadena: ninguna clave del set empieza así. Una clave a la que el prefijo no le entra se deja afuera y se cuenta. El export MUST estar en un directorio `revision-eval-*` hijo directo del temporal del sistema; si no está, la corrida se rechaza sin crear ni borrar nada. Ese directorio se borra al terminar, salga bien o mal (`run_with_background`, `run.rs`). El reporte cuenta qué tuvo el fondo (`background`, y `background_saves` por brazo), sin texto ni claves. `save` valida tipo y clave antes de encolar, y devuelve lo que el worker informa del save (`IngestReport`, `crates/clawg-core/src/memory/ingest/worker.rs:82`): sus filas, las candidatas del detector y las filas reemplazadas. `EvalIngest::send` (`eval_api.rs:589`) sigue guardando sin proyecto ni clave para `rag-eval --agent-view` y `conflict-eval`.

En el brazo sin clave, cada transición MUST quedar en exactamente una clase (`classify`, `chains.rs:195`), mirando la versión nueva contra la anterior:

| Clase | Condición |
|---|---|
| `escalated` | hay entre ambas un par `memory_conflict` escalado |
| `pending` | hay entre ambas un par `pending` |
| `no_mark` | no hay par, por una de cuatro razones: `not_claim_bearing` (el tipo no afirma, `is_claim_type`, `eval_api.rs:799`), `out_of_pool` (alguna distancia dentro de la banda), `below_floor` (alguna menor que `NEAR_DUPLICATE_FLOOR`) o `above_threshold` (todas en `CONTRADICTION_THRESHOLD` o más), en ese orden |

El par se lee del store (`conflict_pairs`, `eval_api.rs:670`), con cualquier fila de cada versión. Las distancias salen de `row_distances` (`eval_api.rs:698`, `vec_distance_l2` sobre `memory_vectors`, la misma distancia del KNN). Se miden entre las filas de la nueva que la anterior no tiene, que son con las que el detector probó, y las filas propias de la anterior (`compared_rows`, `chains.rs:110`). Una versión larga que repite casi todo el texto de la anterior guarda cada pedazo sin cambios como una sola fila que los dos saves tienen, y esa fila es de la versión más nueva que la tiene (`own_rows`, `chains.rs:95`). Si la nueva tiene todas las filas de la anterior, la transición es `below_floor`. Las constantes de la banda son las del detector, reexportadas y no copiadas (`eval_api.rs:805-806`; `crates/clawg-core/src/memory/revision/contradiction.rs:45` y `:37`). `out_of_pool` se deduce por descarte, sin recalcular el pool del detector (`CANDIDATE_POOL`, `contradiction.rs:58`).

Una versión está viva si alguna de sus filas propias está `active` o `disputed` (`is_live`, `chains.rs:115`). Las cuatro razones MUST sumar el total de `no_mark`, y las tres clases, el de transiciones. El reporte (`m1`, `chains.rs:462`) da conteo, tasa e intervalo de Wilson al 95 % (z = 1,96, `stats.rs:12`) por clase y razón, y los mismos cortes por `change`, `lang` y tipo. Da además `above`, las transiciones en que la vieja aparece arriba de la nueva, y `unmarked_or_above`, las que son `no_mark` o `above`, contadas una vez.

**Tests:** `every_transition_falls_in_exactly_one_class`, `a_far_pair_is_no_mark_above_the_threshold`, `a_close_pair_of_decisions_is_escalated`, `a_row_beyond_the_candidate_pool_is_out_of_pool`, `a_type_that_asserts_nothing_is_not_claim_bearing`, `the_band_is_the_detectors`, `the_pair_is_read_between_the_two_versions_only`, `a_row_two_versions_share_is_the_newer_ones`, `the_rows_a_transition_compares_leave_out_the_ones_both_hold`, `an_older_version_the_newer_holds_whole_is_below_the_floor`, `a_row_is_live_while_it_is_active_or_disputed`, `the_control_arm_stores_only_the_last_version`, `the_control_saves_each_last_version_in_the_keyed_arms_order`, `the_other_arms_save_every_version_one_round_at_a_time`, `the_bare_arms_save_what_the_keyed_arm_saves` y `the_distractors_are_the_requirement_sentences_of_a_spec` (`chains.rs`); `a_rate_carries_its_wilson_interval` (`stats.rs`); `save_stores_under_the_agent_project_and_key_it_is_given`, `a_second_save_under_the_same_key_reports_the_first_as_replaced`, `save_reports_the_candidates_the_detector_paired`, `save_with_an_invalid_key_fails`, `joined_pieces_equal_the_text_read_memory_returns`, `the_band_constants_are_the_detectors`, `row_distances_equal_the_knn_distance`, `row_distances_of_nothing_is_nothing`, `dropping_the_superseded_vectors_leaves_every_live_row_its_own` y `dropping_the_superseded_text_leaves_the_live_rows_matchable` (`eval_api.rs`); `the_router_lists_a_revised_row_superseded_by_the_new_one`, `a_fake_chains_run_stores_every_arm_and_reports_whole`, `a_scratch_dir_outside_the_temp_dir_is_refused_before_anything_is_created`, `the_repository_specs_give_at_least_two_hundred_distractors`, `a_fake_chains_run_stores_the_background_in_every_arm_and_removes_its_export` y `a_background_outside_a_work_dir_is_refused_and_left_alone` (`run.rs`); `the_background_keeps_the_saves_a_replay_leaves_live_with_their_keys_behind_the_prefix` y `no_key_of_the_shipped_chain_set_sits_behind_the_background_prefix` (`store.rs`).

### `chains`: lo que ve el agente (M2)

Para cada cadena y cada brazo, `chains` MUST hacer la `query` por el router en proceso y cortar el resultado como el puente (`relevant_hits` y `format_search`, `crates/clawg-cli/src/mcp/tools.rs:71` y `:108`, y el prompt de `recall_context`). Los ids se leen en el orden en que cada salida los imprime: `N. #id` en `search_memory` y la cabecera `[fecha #id` de cada hit en el prompt (`search_ids` y `context_ids`, `chains.rs:218` y `:234`). La posición de una versión en una salida es la del primer hit, contando desde 1, que tiene una fila propia de ella; si no aparece ninguno, es `none`. En una transición, la vieja queda **arriba** de la nueva si en alguna salida aparece antes que ella, o aparece y la nueva no (`above`, `chains.rs:261`).

**M2 pasa** (`m2`, `chains.rs:349`) cuando, en el brazo con clave y en todas las cadenas, se cumplen tres condiciones:
- (a) hay una sola versión viva por clave;
- (b) ninguna versión vieja aparece en `search_memory` ni en `recall_context`;
- (c) la última queda en el mismo puesto que en `keyed_unindexed`, en las dos salidas a la vez y en todas las cadenas salvo a lo sumo dos (`MAX_MOVED`, `chains.rs:303`; 38 de 40). En ninguna baja dos puestos o más, ni falta donde `keyed_unindexed` la muestra.

`keyed_unindexed` es el contrafáctico porque es el mismo store con las versiones viejas fuera de todo índice, así que ellas son lo único que distingue a los dos brazos. El control difiere además en la historia del store: las filas `superseded`, los pares que el detector escribió contra versiones que todavía estaban vivas y las edades de las filas. Esa historia ordena los hits de puntaje casi igual. Por eso la misma comparación contra el control queda en el reporte como referencia (`m2_control`). Hasta revision-recheck (70), (c) comparaba contra el control: el contrafáctico se cambió después de medir, porque tres ablaciones mostraron esa diferencia (ver la baseline).

El reporte da cada condición, el veredicto, las cadenas que se movieron y las que lo rompen, y las posiciones de cada versión por brazo y por cadena.

**Tests:** `the_ids_are_read_in_the_order_each_output_prints_them`, `a_version_is_placed_by_the_first_hit_of_a_row_of_its_own`, `an_old_version_above_the_new_one_is_recorded`, `m2_passes_when_all_three_conditions_hold`, `m2_fails_when_an_old_version_shows`, `m2_fails_when_the_last_drops_two_places` y `m2_needs_thirty_eight_matching_chains` (`chains.rs`).

### `chains`: lo que cuesta la clave (M4)

Con el tokenizador de las líneas de base (`EvalTokenCounter::real`, `eval_api.rs:857`) y sobre las consultas del brazo con clave, `chains` MUST informar (`m4`, `cost.rs:202`):

1. los tokens y los bytes de la respuesta de `search_memory` con ` topic=K` y sin ella. Es la misma respuesta formateada dos veces, con el proyecto del save de cada fila, porque `format_search` muestra la clave sólo donde un save la revisaría (`search_pair`, `cost.rs:87`);
2. los del prompt de `recall_context` reescrito con ` topic=K` en la cabecera de cada hit con clave de LAST SESSION, RECENT y LONG-TERM, delante de ` by ` o del primer `]` (`rewrite_prompt`, `cost.rs:57`), contra el mismo prompt sin reescribir. Se cuenta cuántos prompts pasan de 8.000 bytes, sin recortar, porque el recorte es del producto;
3. de los dos anteriores, una cota de arriba para «todas las filas con clave», que pone la clave más larga del set en cada hit sin clave;
4. el costo fijo de la clave en cada sesión: los tokens de su descripción en el schema de `save_memory` y los de su párrafo de `protocol.md`, leídos de `agent_contract.json` y de `protocol.md` compilados en el binario (`fixed_cost`, `cost.rs:169`);
5. los tokens de una línea de aviso de referencia, fijada antes de medir (`WARNING_LINE`, `cost.rs:24`). Su costo por save lo da `store`. Es la línea en inglés: un test la compara con la que da el puente sin preferencia (`topic_key_warning(Lang::En, 123)`, `crates/clawg-cli/src/mcp/tools.rs:373`). La que el puente da en una sesión en español ([`specs/mcp`](../mcp/spec.md), AL4) no se midió en tokens.

La reescritura vive en la herramienta: en producción, `recall_context` no muestra la clave (`format_hit_line`, `crates/clawg-core/src/memory/retrieval/prompt_builder.rs:763`).

**Tests:** `the_rewrite_adds_the_key_only_to_keyed_hits`, `the_byte_delta_is_the_sum_of_the_added_keys`, `a_prompt_over_budget_after_the_rewrite_is_counted`, `m4_reports_the_fixed_cost_of_the_key_from_the_contract_and_the_protocol`, `the_key_of_a_search_hit_shows_for_the_save_project_of_its_row` y `m4_sums_the_queries_and_prices_the_warning_line` (`cost.rs`); `the_rewrite_finds_every_keyed_header_of_a_real_prompt` y `the_production_context_still_omits_the_key` (`run.rs`), los dos sobre prompts del router en proceso.

### `store`: revisiones en un store real (M5)

`store` va en dos pasos, porque etiquetar lleva horas. El primero, `--export`, MUST leer un `clawg export --include-deleted` con `format::parse` (`crates/clawg-core/src/memory/portability/format.rs:176`; `read_export`, `store.rs:93`) y unir los pedazos de cada save (`join_pieces`, `eval_api.rs:793`). Si falta un pedazo, el texto queda cortado en tramos. Un formato o una versión desconocidos MUST fallar antes de escribir nada.

**Sin reproducir**, MUST contar: filas y saves; saves con clave; saves de hecho, decisión o preferencia guardados desde la primera clave del store; filas `superseded` por `revision` y por `verdict` (`supersede_cause`); pares juzgados `supersedes`; líneas inválidas; y saves sin agente, que no se envían.

**Reproduciendo**, MUST pasar cada save por `EvalIngest::save` en orden de `(created_at, id)`, con su agente, su proyecto, su tipo y su clave. Nunca usa `import`, que no corre el detector (`crates/clawg-core/src/memory/portability/import.rs:3-5`). El aviso **dispara** (`analyse`, `store.rs:237`) en un save que cumple cuatro condiciones: no tiene clave, es de un tipo que afirma, insertó alguna fila, y entre sus candidatas (`related`) hay una fila de un save anterior de su mismo agente y proyecto, las únicas que una clave podría revisar (`topic.rs:81-86`). Además se cuentan aparte tres cosas: el save cuya única candidata es de otro proyecto, el disparo cuya candidata estaba borrada o reemplazada por veredicto en el store real (porque no se reproducen borrados ni veredictos, es una cota de ese sesgo) y los saves sin clave de un tipo que no afirma. Esos últimos quedan fuera de la población, pero entran en el promedio por save. La **población** son los que disparan más el **resto**, que son los saves sin clave de un tipo que afirma con un save anterior vivo de su agente y proyecto (`store.rs:307`). Un save que sólo reforzó filas no es una revisión y no se etiqueta.

**Etiquetando**, el primer paso MUST dejar `labels.jsonl` y `replay.json` en el directorio de trabajo. Se etiquetan todos los saves que disparan, cada uno con su candidata más cercana en el alcance, y una muestra de hasta 50 del resto (`SAMPLE_OF_REST`, `store.rs:22`), cada uno con su save anterior vivo más cercano por `row_distances`. La muestra y el orden salen de `SplitMix64` con una semilla fija (`DEFAULT_SEED`, `store.rs:19`; `--seed` la cambia): la misma semilla da la misma muestra, y el archivo no dice cuál par disparó. Cada línea es `{"n", "earlier", "later", "proposed": null, "label": null}`, con `proposed` (lo que propone un agente) y `label` (lo que decide el dueño del store) en `revision` u `other`. El nuevo es una **revisión** si trata el mismo tema que el anterior con otro valor, alcance o motivo, de modo que el anterior ya no vale tal como está escrito. `replay.json` guarda por par si disparó y su tipo, y los conteos, sin texto.

El segundo paso, `--labels` (`score`, `store.rs:570`), MUST rechazar un archivo con algún `label` vacío o inválido, MUST puntuar sólo con `label` y MUST informar el acuerdo entre `proposed` y `label` sobre los pares que llevan los dos. El reporte da:

- la tasa de revisión entre los que disparan, con su intervalo de Wilson;
- la prevalencia en la población, que cuenta a los que disparan como censo y al resto como muestra: `(k_disparo + n_resto · wilson_lo(k_muestra, n_muestra)) / N` como cota inferior. Con 50 o menos en el resto, se etiquetan todos y la cota es Wilson de `k/N`;
- el costo del aviso: sus tokens donde aparece y su media por save del flujo (tokens × saves que disparan / saves enviados);
- cada umbral de la fila «Aviso» de la [propuesta](../../changes/archive/2026-10-21-revision-eval/proposal.md#umbrales-fijados-antes-de-medir), con su valor y `met`.

**Privacidad.** El export debe estar en un directorio `revision-eval-*` hijo directo del temporal del sistema (`work_dir`, `run.rs:537`). Si no, el paso se rechaza sin crear ni borrar nada. Todo lo que lleva texto guardado (el export, las etiquetas, `replay.json` y el store de la reproducción) MUST quedar en ese directorio, nunca en el repositorio. El store de la reproducción se borra al final del primer paso. El directorio entero se borra al final del segundo, y también ante cualquier error, salvo un archivo de etiquetas sin terminar, que lo conserva porque las horas de etiquetado están en él. El resultado de `store` MUST llevar sólo conteos, tasas e intervalos, sin texto, ids de fila ni claves.

**Tests:** `the_counts_that_need_no_replay_come_from_the_parsed_export`, `the_pieces_of_a_save_are_joined_and_a_missing_one_cuts_the_text`, `an_unknown_export_format_writes_nothing`, `the_nearest_earlier_save_is_looked_up_within_agent_and_project`, `a_save_a_key_replaced_is_no_longer_an_earlier_save`, `the_warning_fires_on_an_unkeyed_claim_with_a_candidate_of_its_own_scope`, `an_unkeyed_save_of_a_type_that_asserts_nothing_still_counts_in_the_per_save_mean`, `a_candidate_of_another_project_does_not_fire`, `every_firing_save_is_labelled_plus_a_seeded_sample`, `the_same_seed_picks_the_same_sample`, `the_labels_file_does_not_say_which_pair_fired`, `a_labels_file_with_an_empty_label_is_refused`, `the_score_reads_only_the_owners_label_and_reports_the_agreement`, `the_prevalence_bound_counts_the_firing_as_a_census_and_the_rest_as_a_sample` y `the_thresholds_read_the_proposals_table` (`store.rs`); `splitmix_matches_the_golden_mine_sequence` y `a_shuffle_keeps_every_item_and_repeats_for_a_seed` (`stats.rs`); `a_fake_store_run_counts_and_labels_a_small_export`, `the_working_files_are_removed_even_when_the_run_fails`, `a_labels_file_the_owner_has_not_finished_keeps_the_directory`, `a_working_directory_outside_the_temp_dir_is_refused_and_left_alone` (`run.rs`); `the_results_file_of_store_holds_no_stored_text` (`main.rs`).

### Resultados

Una corrida `--real` de `chains`, y `store --labels` después de una reproducción `--real`, MUST escribir `docs/eval/results/{fecha}-real-revision-eval-{chains|store}[-{tag}].json` (`results_filename`, `main.rs:123`; `--tag` nombra una segunda corrida del día). Un archivo existente MUST NOT pisarse: se comprueba antes de correr y se abre con `create_new` (`main.rs:172`). La cabecera lleva la fecha, el contrato del modelo y la versión de clawg. En `chains` lleva también la `version` y el sha256 del set y los distractores, y en `store`, el formato y la versión del export (sin ruta ni nombre) y la semilla. `--fake` sólo imprime.

**Tests:** `the_arguments_parse`, `the_arguments_of_store_parse`, `the_result_file_is_named_by_date_and_tag`, `a_result_is_never_written_over_an_existing_file` y `a_result_header_names_the_model_contract_and_the_set_hash` (`main.rs`).

## `rag-eval --docs`: medir el índice de documentación

```
rag-eval (--fake | --real) --docs [--root <dir>] [--golden <path>] [--no-cache]
                                  [--out <dir>] [--tag <slug>] [--force]
```

Mide docs y código juntos ([`specs/project-docs`](../project-docs/spec.md)) y MUST:

- indexar la raíz (por defecto, el workspace de `clawg-eval`: `default_docs_root`, `cli.rs:302`) en un store temporal con el embedder elegido, que se borra al terminar. No toca el store de memorias de ningún perfil; con `--real` el modelo se toma del directorio de datos que resuelve `production_base_dir` (`main.rs:79`), el mismo caché que usa el resto de `rag-eval --real`. Con `--real` los vectores de los pasajes pasan por una memoria en disco que evita embeber dos veces el mismo texto (IC3 a IC5, abajo), salvo con `--no-cache`;
- leer el golden set de docs (por defecto `crates/clawg-eval/golden/project-docs.json`, `default_docs_golden_path`, `cli.rs:297`; `deny_unknown_fields`): una lista de `{ "id", "question", "expected": [{ "path", "heading"? }] }`, con ids únicos, preguntas no vacías y al menos un `expected` por pregunta;
- contar un acierto cuando un hit tiene la ruta esperada y, si se da `heading`, el último tramo de su breadcrumb igual a ese encabezado (`matches`, `crates/clawg-eval/src/bin/rag-eval/docs.rs:172`); la posición de una pregunta es la del primer hit que acierta con cualquiera de sus `expected`, entre los 10 primeros;
- reportar por stdout Hit@1, Hit@3, Hit@5 y MRR@10 para todas las preguntas y, aparte, para las de docs y las de código (según la primera ruta esperada), el tiempo de indexado, la cantidad de docs, de pasajes y de salteados, y el detalle de cada pregunta (para una que no acierta primera, qué esperaba y qué salió primero), más las fases del refresco (IC8). Con `--real` escribe además el archivo de resultados `{fecha}-real-docs[-{tag}].json` en el directorio de `--out` (`results_path`, `docs.rs:389`; un archivo existente sin `--force` es la salida 4), y `rag-eval --diff` compara dos de esos archivos (`diff_files`, `docs.rs:502`; `render_diff`, `:567`); la forma del archivo y esa comparación son DQ3 y DQ4, abajo. Con `--fake` sólo imprime y no escribe archivo;
- rechazar `--docs` junto a `--audit`, `--follow-up`, `--agent-view`, `--lexical-only` o los flags de sweep (`--sweep-imp`, `--sweep-cos-floor`, `--sweep-lexical`, `--sweep-bm25-weight`, `--sweep-common-ratio`, `--fts-tokenizer`), y `--root` o `--no-cache` sin `--docs`; el rechazo es un error de uso (salida 1);
- salir con 2 si el golden set no se puede leer o no valida, o si un `expected` nombra un doc que el corpus no tiene (`check_corpus`, `docs.rs:88`): así un doc renombrado rompe la medición en vez de bajarla en silencio;
- fallar nombrando el doc si el indexado dejó uno como estaba por un vector inservible (`RefreshReport::failed`, [`specs/project-docs`](../project-docs/spec.md), «Refresco incremental»), en lugar de medir sin él.

El golden set de docs se versiona porque pregunta sobre los docs públicos de este repo, a diferencia de `docs/eval/golden.json`. Sus preguntas evitan las palabras del pasaje que las responde, para medir sentido y no coincidencia léxica; cuando el mismo contenido vive en dos archivos, cualquiera cuenta.

**Tests:** `the_docs_golden_set_parses_and_rejects_unknown_fields`, `hits_count_when_path_and_heading_match`, `an_expected_doc_missing_from_the_corpus_fails_validation`, `the_report_scores_docs_and_code_apart` y `the_shipped_golden_set_names_docs_this_workspace_has` en `crates/clawg-eval/src/bin/rag-eval/docs.rs`; `docs_reads_its_own_golden_set_and_this_workspace_by_default`, `docs_takes_a_root_and_a_golden_set`, `root_without_docs_is_an_error` y `docs_with_another_mode_is_an_error` en `crates/clawg-eval/src/bin/rag-eval/cli.rs`; `a_doc_index_answers_from_the_root_it_indexed` y `a_doc_the_index_could_not_embed_fails_the_measurement` en `crates/clawg-core/src/eval_api.rs`; `docs_mode_runs_end_to_end_with_the_fake_embedder` y `docs_mode_refuses_a_golden_set_naming_a_doc_the_root_lacks` en `crates/clawg-eval/tests/docs_mode.rs`.

### DQ1. El corpus medido no cita las preguntas

`rag-eval --docs` MUST dejar fuera del índice que mide todo doc del corpus cuyo texto contiene, con los espacios plegados a uno y sin distinguir mayúsculas, la pregunta de algún caso del golden de docs (`quoting_docs`, `docs.rs:107`; un doc que no es UTF-8 no cita nada, y el índice también lo saltea). El filtro MUST vivir en la ruta de evaluación. El refresco recibe las rutas que deja fuera y no las lee (`refresh`, `crates/clawg-core/src/memory/project_docs/mod.rs:486`, y `scan`, `:466`). El daemon le pasa un conjunto vacío, `corpus::walk` no cambia, y `EvalDocIndex::index` (`crates/clawg-core/src/eval_api.rs:1485`) recibe la lista del eval. Un doc dejado fuera no se indexa, no puede salir como hit y no cuenta en `RefreshReport::docs`. El informe MUST decir cuántos docs dejó fuera y cuáles, por ruta relativa, y el archivo de resultados los lleva en `corpus.left_out` (DQ3).

#### Escenario: un doc que cita una pregunta
- GIVEN una raíz con `README.md`, que responde la pregunta q1, y `notes.md`, que la copia textual
- WHEN corre `rag-eval --fake --docs`
- THEN `notes.md` no está entre los docs indexados ni puede salir como hit, y el informe dice `left out 1 doc quoting a question: notes.md`

#### Escenario: una cita con otros saltos de línea
- GIVEN un doc que tiene la pregunta partida en dos líneas y con otra capitalización
- WHEN se decide qué docs citan una pregunta
- THEN ese doc la cita

#### Escenario: nada que excluir
- GIVEN una raíz sin docs que citen preguntas
- WHEN corre `rag-eval --fake --docs`
- THEN el informe dice `left out 0 docs quoting a question` y los números son los de antes

**Tests:** `a_doc_quotes_a_question_across_lines_and_case`, `quoting_docs_names_only_the_docs_that_quote` y `the_report_names_the_docs_it_left_out` en `crates/clawg-eval/src/bin/rag-eval/docs.rs`; `a_doc_left_out_is_neither_indexed_nor_counted` en `crates/clawg-core/src/memory/project_docs/mod.rs`; `docs_mode_leaves_out_a_doc_that_quotes_a_question` en `crates/clawg-eval/tests/docs_mode.rs`.

### DQ2. Un golden que no puede medir es inválido

- Si un doc que un caso espera cita la pregunta de algún caso, `rag-eval --docs` MUST salir con 2 nombrando el caso y el doc, antes de indexar (`check_quotes`, `docs.rs:120`): medirlo sería medir coincidencia textual, y dejarlo fuera en silencio haría fallar `check_corpus` con un mensaje que no dice por qué.
- Un `expected` con `heading` que no es el último segmento del breadcrumb de ningún pasaje de su doc MUST salir con 2 nombrando el caso, el doc y el heading, antes de indexar (`check_headings`, `docs.rs:134`; `expected_breadcrumbs`, `:153`; los dos corren en `measure_with`, `:741`, antes del indexado). El doc se parte como lo parte el índice, con el mismo enmascarado y el mismo splitter y sin embeber (`project_docs::passages`, `mod.rs:371`, que comparten el refresco y el eval, y `EvalDocIndex::breadcrumbs`, `eval_api.rs:1532`). Un heading renombrado, o uno cuya sección sólo tiene subsecciones, deja la pregunta sin pasaje que pueda responderla y bajaría la medición en silencio.
- Un `expected` que no está en el corpus MUST seguir saliendo con 2 (`check_corpus`, arriba).

#### Escenario: un `expected` que copia su pregunta
- GIVEN un caso q1 que espera `notes.md`, y `notes.md` copia la pregunta de q1
- WHEN corre `rag-eval --fake --docs`
- THEN sale con 2, y stderr nombra `q1` y `notes.md`

#### Escenario: un heading sin pasaje propio
- GIVEN un caso q1 que espera `README.md > Proyecto`, y en `README.md` la sección `Proyecto` sólo tiene subsecciones
- WHEN corre `rag-eval --fake --docs`
- THEN sale con 2 sin indexar, y stderr nombra `q1` y `README.md > Proyecto`

**Tests:** `an_expected_doc_that_quotes_a_question_fails_validation` y `an_expected_heading_no_passage_ends_in_fails_validation` en `docs.rs`; `a_doc_index_names_a_docs_breadcrumbs_without_indexing_it` en `eval_api.rs`; `docs_mode_refuses_an_expected_doc_that_quotes_a_question` y `docs_mode_refuses_an_expected_heading_no_passage_ends_in` en `docs_mode.rs`.

### DQ3. El archivo de resultados de docs

`rag-eval --real --docs` MUST escribir `{fecha}-real-docs.json`, o `{fecha}-real-docs-{tag}.json` con `--tag`, en el directorio de `--out` (por defecto `docs/eval/results/`, fuera de git; `results_path`, `docs.rs:389`). Un archivo existente MUST NOT pisarse sin `--force` (salida 4), y la comprobación MUST hacerse antes de indexar, porque el indexado real tarda minutos (`write_results`, `:398`). `--fake --docs` MUST sólo imprimir: el embedder falso no mide calidad, y un archivo suyo confundiría un `--diff`. El archivo (`DocsResults`, `:323`) MUST llevar:

- `kind: "docs"`, la fecha, el modo, el tag, el `model_id` del embedder y el sha corto de git;
- el golden: su sha256 y la cantidad de casos, sin ruta absoluta;
- el corpus: docs, pasajes, salteados y las rutas relativas que DQ1 dejó fuera (`left_out`);
- el tiempo de indexado en segundos y el bloque `index` (IC8);
- `aggregate`: Hit@1, Hit@3, Hit@5 y MRR@10 de todas las preguntas, y aparte de docs y de código;
- `per_case`: por pregunta, `id`, `code`, `rank` (desde 1, `null` fuera de los 10 primeros) y `top`, el breadcrumb del primer hit.

MUST NOT llevar el texto de ningún pasaje ni rutas absolutas.

#### Escenario
- GIVEN dos preguntas, una en el puesto 2 y otra sin acierto
- WHEN se arman los resultados y se escriben en un directorio temporal
- THEN el archivo se llama `{fecha}-real-docs.json`, `per_case` trae `rank` 2 y `null`, y un segundo intento sin `--force` falla con `AlreadyExists`

**Tests:** `docs_results_name_their_file_and_refuse_to_overwrite` y `docs_results_carry_ranks_and_no_text` en `docs.rs`; `docs_mode_with_the_fake_embedder_writes_no_file` en `docs_mode.rs`.

### DQ4. `--diff` de dos corridas de docs

`rag-eval --diff A B` lee los dos archivos una vez y elige el diff por `kind` (`run_diff`, `crates/clawg-eval/src/bin/rag-eval/main.rs:991`; `diff_values`, `docs.rs:511`; `render_diff`, `:567`). Con dos archivos `kind: "docs"` MUST unir las preguntas por `id` y MUST informar, para todas y aparte para docs y para código, cuántas mejoraron y cuántas empeoraron en Hit@1, Hit@3 y Hit@5, con el p exacto pareado (`stats::mcnemar_exact`), y el cambio medio de MRR@10 con su intervalo bootstrap (`paired_bootstrap_ci`, con la semilla de `diff.rs`), así que el p y el intervalo se leen igual que los de memorias. MUST nombrar las preguntas que entraron o salieron del top 3 y las que están en un solo archivo (fuera de la cuenta), y avisar cuando los dos archivos difieren en el sha256 del golden o en los docs excluidos. El veredicto primario es Hit@3: con `--fail-on-regression` MUST salir con 6 si Hit@3 empeora con p < 0,05. Un archivo de docs contra uno que no es de docs MUST ser un error (salida 1).

#### Escenario: una pregunta sale del top 3
- GIVEN A con q1 en el puesto 1 y q2 en el 4, y B con q1 en el 5 y q2 en el 2
- WHEN corre `rag-eval --diff A B`
- THEN Hit@3 da 1 mejor y 1 peor, p = 1, y el informe nombra `q1` como salida del top 3 y `q2` como entrada

#### Escenario: archivos de dos clases
- GIVEN A de docs y B de memorias
- WHEN corre `rag-eval --diff A B`
- THEN sale con 1 y dice que no compara una corrida de docs con una de memorias

**Tests:** `a_docs_diff_counts_moves_and_names_the_top_3_changes`, `a_docs_diff_splits_docs_and_code` y `a_docs_diff_warns_when_the_corpus_differs` en `docs.rs`; `a_docs_file_against_a_memory_file_is_an_error` y `a_docs_hit_at_3_regression_fails_the_run` en `main.rs`.

### DQ5. El golden de docs

`crates/clawg-eval/golden/project-docs.json` MUST tener al menos 40 preguntas con respuesta, al menos 15 de docs y 15 de código, que sigan evitando las palabras del pasaje que las responde. `the_shipped_golden_set_names_docs_this_workspace_has` MUST comprobar que cada doc esperado está en el corpus, que ninguno cita una pregunta, que cada heading esperado tiene un pasaje (DQ2) y la cantidad mínima, no un número exacto. Un caso que se quita MUST reponerse con un id nuevo: `--diff` une por `id`, y reusar uno uniría dos preguntas distintas. Las preguntas sin respuesta quedan para el piso de relevancia, porque el formato exige un `expected` por caso.

Como cada pregunta comparte con su respuesta, a lo sumo, palabras vacías, este golden mide el canal denso. El canal léxico sólo llega a la respuesta por esas palabras, así que una mejora suya (una expresión propia de docs, identificadores partidos, una ruta como frase) no se puede medir con él: necesita preguntas que nombren lo que su pasaje dice, como un identificador, una ruta o un término propio.

**Tests:** `the_shipped_golden_set_names_docs_this_workspace_has` en `docs.rs`.

Lo que sigue es lo que cuesta ese indexado y cómo no pagar dos veces el mismo vector. Las salidas de `rag-eval` son las de `crates/clawg-eval/src/bin/rag-eval/main.rs:53-63`: 1 fallo de ejecución o de uso, 2 golden inválido, 3 sin modelo, 4 archivo de resultados existente, 6 regresión. Las fases del refresco que se suman (`scan`, `read`, `mask`, `split`, `lookup`, `embed`, `write`) son las de IC1 de [`specs/project-docs`](../project-docs/spec.md). Los tests de IC3 a IC8 usan embedders falsos, no necesitan el modelo y no dejan nada en el temporal del sistema (`crate::test_dir::test_dir()` en `clawg-core`, `TempPath` en `rag-eval`).

### IC3. La clave de la memoria de vectores

`rag-eval --real --docs` MUST identificar cada vector guardado por una clave: el SHA-256 de, en este orden, `model_id`, `dimensions`, el prefijo de consulta y el de pasaje (`E5_QUERY_PREFIX` y `E5_PASSAGE_PREFIX`, `crates/clawg-core/src/memory/embedding/embedder.rs:120` y `:141`), el SHA-256 del `model.onnx` (`MODEL_SHA256`, `crates/clawg-core/src/memory/embedding/model_download.rs:63`), el rol, el texto exacto con su prefijo y la marca de la máquina: sistema, arquitectura, AVX2, AVX-512F y FMA, los campos de `EvalCpu` (`crates/clawg-core/src/eval_api.rs:637`), y los hilos con que se arma la sesión (`session_threads`, `embedder.rs:543`, que usa `session_builder`, `:554`: otro número de hilos cambia cómo ONNX Runtime reparte y suma el trabajo, y puede mover los últimos bits). Cada componente de texto entra a la clave detrás de su largo, de modo que no se confunda con el vecino (`hash_contract`, `crates/clawg-core/src/eval_api/vector_memo.rs:48`; `memo_key`, `:70`). Si cambia cualquiera, la clave cambia y el vector guardado MUST NOT usarse (`from_memo = 0` para ese texto). La clave es pura: no lee disco ni reloj.

Una máquina distinta nunca usa los vectores de otra, porque ahí los últimos bits cambian (documentado en `EvalCpu`, `eval_api.rs:632-636`): no hay tolerancia.

#### Escenario: otro prefijo
- GIVEN una memoria llena con un embedder falso de prefijo de pasaje `"query: "`
- WHEN se indexa el mismo árbol con el mismo embedder con prefijo `"passage: "`
- THEN `from_memo` vale 0 y se embeben todos los pasajes

#### Escenario: otro modelo, otra dimensión
- GIVEN una memoria llena con el modelo `m1` de 384 dimensiones
- WHEN se indexa con `m2`, o con `m1` de 768 dimensiones
- THEN `from_memo` vale 0 en los dos casos

#### Escenario: otro SHA del `model.onnx`
- GIVEN una memoria llena con un SHA de modelo dado
- WHEN se indexa con otro SHA y todo lo demás igual
- THEN `from_memo` vale 0

#### Escenario: otro rol
- GIVEN una memoria con el vector de un texto como pasaje
- WHEN se pide el mismo texto como consulta
- THEN la clave es otra y no hay vector guardado

#### Escenario: otro texto
- GIVEN una memoria con el vector de un texto
- WHEN se pide el mismo texto con un solo carácter distinto, incluido un espacio, o con otro prefijo ya aplicado
- THEN la clave es otra

#### Escenario: otra máquina
- GIVEN una memoria hecha con una marca de máquina
- WHEN la marca difiere en el sistema, la arquitectura, AVX2, AVX-512F, FMA o los hilos, uno por uno
- THEN la clave es otra en cada caso y `from_memo` vale 0

#### Escenario: lo mismo da la misma clave
- GIVEN dos contratos, roles, textos y marcas iguales
- WHEN se calcula la clave dos veces, en dos procesos
- THEN es la misma

**Tests:** `the_memo_key_changes_with_each_component_of_the_contract` (tabla: un componente por fila, de a uno), `the_memo_key_separates_neighbouring_components` (`("ab","c")` frente a `("a","bc")`), `the_memo_key_is_stable` (un literal de SHA-256, que vale entre procesos) y `a_memo_made_under_another_contract_is_not_used` (embedder falso de prefijo, modelo y SHA configurables) en `crates/clawg-core/src/eval_api/vector_memo.rs`.

### IC4. Cómo una corrida usa la memoria

La memoria de vectores MUST ser un decorador de `Embedder` dentro de `eval_api` (`MemoEmbedder`, `vector_memo.rs:286`, detrás de `EvalMemo`, `:370`, que arma `EvalEmbedder`, `eval_api.rs:550`); el embedder de producción MUST NOT cambiar. MUST estar activa por defecto en `rag-eval --real --docs`, y MUST valer sólo para los pasajes: las preguntas (rol de consulta) MUST NOT pasar por ella ni escribirse en ella.

Por cada pedido de pasajes el decorador MUST consultar la memoria **tal como estaba al empezar la corrida**, devolver lo que tiene y mandar el resto al embedder de verdad en **una sola llamada**, en el orden en que llegó, de modo que con la memoria vacía se embeba en las mismas tandas que sin decorador. Los vectores nuevos se agregan a la memoria **al terminar de indexar** (`EvalMemo::finish`, `vector_memo.rs:454`), haya terminado bien o no (cada vector guardado pasó los controles de una respuesta), y MUST NOT entrar a la consulta de esa misma corrida. Una corrida que no agregó nada MUST NOT reescribir el archivo. Un texto repetido dentro de la corrida que la memoria no tenía se embebe cada vez, como sin memoria, y se guarda una sola vez.

- `--no-cache` MUST NOT leer ni escribir la memoria: la carpeta queda byte por byte como estaba, y no se crea si no existía.
- `--fake` MUST NOT usarla nunca; `--no-cache` sin `--docs` MUST ser un error de uso (salida 1), como `--root` sin `--docs`. Sólo una corrida `--real --docs` sin `--no-cache` tiene carpeta de memoria (`memo_dir`, `crates/clawg-eval/src/bin/rag-eval/cli.rs:330`).
- Vive en `docs/eval/cache/`, resuelta como `default_out_dir` (`default_cache_dir`, `cli.rs:319`; `default_out_dir`, `:308`), sin depender del directorio de trabajo, junto a `docs/eval/results/` y fuera de git (`docs/eval/**`, `.gitignore:32`). No hay bandera para elegir otra carpeta. Hay un archivo por contrato (`docs-vectors-{16 hex}.bin`, `memo_file_name`, `vector_memo.rs:107`), así que una corrida de otro contrato no toma por ilegible, ni reemplaza, el de otro.
- MUST guardar sólo claves y vectores (los `f32` exactos), nunca texto ni rutas.
- Se acumula sin purga: una corrida no borra lo que no usó. Se limpia borrando la carpeta, y `--help` MUST decirlo, con lo que ocupa: 1568 bytes (32 + 384 × 4) por texto distinto y por contrato. MUST NOT dar una cota, porque la memoria crece con el corpus y con cada corrida que embebe un texto que no tiene: con los 18 249 pasajes del 2026-10-31 ocupa 28,6 MB.
- Un doc que cambia MUST embeber sólo los textos que no están en la memoria; los de sus pasajes sin cambios salen de ella.
- Si un vector que devuelve el embedder de verdad no sirve (cuenta distinta, dimensión o valor no finito), el decorador MUST fallar igual que sin memoria y MUST NOT guardarlo.

#### Escenario: la segunda corrida no embebe nada
- GIVEN un árbol indexado una vez con la memoria vacía y un embedder falso que cuenta los textos
- WHEN se indexa otra vez el mismo árbol con el mismo contrato y la memoria que dejó la primera
- THEN el embedder no recibe ningún texto, `from_memo` es `corpus.passages`, `embedded` es 0 y los vectores guardados son los mismos bytes

#### Escenario: la memoria vacía embebe como producción
- GIVEN un árbol con un doc de 20 pasajes y otro de 3, y un embedder falso que anota el tamaño de cada llamada
- WHEN se indexa con la memoria vacía y, aparte, sin decorador
- THEN las llamadas, su orden y sus textos son los mismos

#### Escenario: sólo se embeben los textos nuevos
- GIVEN la memoria llena de un árbol, y un doc en el que se edita una sección
- WHEN se indexa de nuevo
- THEN el embedder recibe sólo los pasajes cuyo texto con prefijo no estaba, en el orden en que llegaron en una sola llamada, y `from_memo + embedded` es `corpus.passages`

#### Escenario: lo nuevo no se usa en la misma corrida
- GIVEN la memoria vacía y dos pedidos de pasajes al decorador con el mismo texto (por el refresco no se arma: el breadcrumb de cada pasaje empieza con la ruta de su doc)
- WHEN se embeben y la corrida termina
- THEN el embedder recibe el texto en los dos pedidos y `from_memo` vale 0; la memoria queda con una sola entrada para ese texto

#### Escenario: las preguntas no pasan por ella
- GIVEN una memoria llena
- WHEN se hace una pregunta (rol de consulta)
- THEN el embedder la recibe y la memoria no cambia

#### Escenario: `--no-cache`
- GIVEN una carpeta `cache/` con una memoria
- WHEN se indexa con `--no-cache`
- THEN se embebe todo, `index.memo.used` vale `false` y la carpeta queda byte por byte como estaba; si no existía, sigue sin existir

#### Escenario: `--fake`
- GIVEN `rag-eval --fake --docs`
- WHEN corre
- THEN no se abre ni se crea la carpeta de la memoria

#### Escenario: la ruta no depende del directorio de trabajo
- GIVEN el binario ejecutado desde otro directorio
- WHEN se resuelve la carpeta de la memoria
- THEN es `docs/eval/cache/` del workspace, al lado de `docs/eval/results/`

#### Escenario: sólo claves y vectores
- GIVEN una memoria escrita tras indexar un árbol con un texto reconocible
- WHEN se leen sus bytes
- THEN no contienen ese texto ni ninguna ruta

**Tests:** `a_full_memo_embeds_nothing_and_stores_the_same_vector_bytes`, `an_empty_memo_embeds_in_the_batches_production_does`, `a_changed_doc_embeds_only_its_new_texts`, `what_a_run_adds_is_not_used_until_the_next_run`, `a_run_that_adds_nothing_does_not_touch_the_file`, `what_a_run_embedded_before_the_index_failed_is_kept`, `questions_never_go_through_the_memo`, `a_vector_the_embedder_returns_unusable_is_not_stored` y `the_memo_file_holds_no_text` (decorador con embedder falso que anota llamadas; carpeta con `test_dir()`) en `crates/clawg-core/src/eval_api/vector_memo.rs`; `the_memo_folder_sits_next_to_the_results_folder`, `no_cache_without_docs_is_an_error`, `the_memo_is_used_only_by_a_real_docs_run_that_did_not_ask_for_none`, `the_help_text_documents_no_cache` y `the_help_text_gives_the_size_of_the_memo_per_text_and_no_bound` en `crates/clawg-eval/src/bin/rag-eval/cli.rs`; `no_cache_leaves_the_folder_byte_for_byte` (compara un resumen de bytes antes y después, y la ausencia de la carpeta) y `docs_mode_with_the_fake_embedder_never_touches_the_memo` en `crates/clawg-eval/src/bin/rag-eval/docs.rs`, con la carpeta de la memoria del `Cli` en un `TempPath`: el binario resuelve siempre la del workspace y ninguna bandera la cambia.

### IC5. Una memoria que no se puede leer

Una memoria truncada, con una cabecera que no es la esperada, de una versión que no se conoce o ilegible MUST ignorarse con un aviso por stderr que nombre el archivo y la causa (`load_memo`, `vector_memo.rs:200`); la corrida MUST embeber todo, como con la memoria vacía, y `index.memo.used` MUST valer `false`. Nunca MUST usarse un vector a medias: un archivo que no se lee entero no aporta ninguno. Una corrida que ignoró una memoria ilegible MUST NOT salir con error por eso. Escribir la memoria MUST NOT dejar nunca un archivo a medias: se escribe a un archivo temporal de la misma carpeta y se renombra (`replace_file`, `vector_memo.rs:225`), y si la escritura falla la memoria anterior queda como estaba y la corrida avisa sin fallar. En el caso de una memoria ilegible, lo que la corrida embebió MUST reemplazarla al terminar.

#### Escenario: truncada
- GIVEN una memoria a la que se le cortó el final a la mitad de un vector
- WHEN se indexa
- THEN se avisa, se embebe todo y `from_memo` vale 0; ningún pasaje usa un vector parcial

#### Escenario: cabecera desconocida o ilegible
- GIVEN un archivo que no empieza con la cabecera de la memoria, o uno de una versión posterior, o uno que no se puede abrir
- WHEN se indexa
- THEN se avisa con el nombre del archivo y se embebe todo

#### Escenario: la escritura se corta
- GIVEN una escritura que falla antes de terminar
- WHEN la corrida cierra
- THEN la memoria anterior sigue intacta, no queda un archivo parcial con el nombre de la memoria, y se avisa

**Tests:** `a_truncated_memo_is_ignored_with_a_warning`, `a_memo_with_an_unknown_header_is_ignored`, `an_unreadable_memo_is_ignored`, `a_memo_that_cannot_be_read_is_replaced_by_what_the_run_embedded`, `a_failed_write_leaves_the_previous_memo` (la escritura se parte con un escritor que falla; sin tocar el modelo) y `a_write_that_fails_is_a_warning_and_not_an_error` en `crates/clawg-core/src/eval_api/vector_memo.rs`.

### IC6. Los tokens

`rag-eval --real --docs` MUST contar los tokens del corpus que indexó, después de indexar, y el archivo de resultados MUST llevarlos en `index.tokens`. Se cuentan sobre el texto de cada pasaje escrito, con el prefijo de pasaje y como lo embebe el modelo: tokenizado y recortado a la ventana de 512 (`window_encodings`, `crates/clawg-core/src/memory/embedding/embedder.rs:262`; el conteo, `lengths_by_doc`, `eval_api.rs:1415`, y `EvalDocIndex::passage_lengths`, `:1478`). Los campos son (`Tokens`, `crates/clawg-eval/src/bin/rag-eval/index_cost.rs:103`):

| Campo | Qué es |
|---|---|
| `real` | La suma de los tokens de cada pasaje dentro de la ventana, sin relleno |
| `padded` | Por doc, en tandas de `EMBED_BATCH` (`embedder.rs:198`) y en el orden del doc, filas × el más largo de la tanda, sumado: lo que corría el modelo cuando el refresco embebía doc por doc y sin ordenar, el contrafactual (`padded`, `index_cost.rs:90`) |
| `padded_ran` | La suma de `embedder.batch_tokens` con `role=passage` de la corrida (`embedder.rs:551`): lo que corrió de verdad |
| `padded_sorted_in_doc` | El cálculo de `padded` con los pasajes de cada doc ordenados de más tokens a menos, los empates en el orden del doc, como `longest_first` (`crates/clawg-core/src/memory/embedding/embedder.rs:202`, que `eval_api.rs:1092` reexporta), el orden con que una importación embebe sus filas (`import.rs:2529`) y con que el refresco embebía un doc de más de una tanda antes de la cola (`padded_sorted`, `index_cost.rs:96`) |
| `padded_sorted_queue` | El cálculo de `padded` con los pasajes de cada grupo de docs que comparten una llamada del refresco ordenados de más tokens a menos, los empates en el orden del plan, y sumado. Los grupos los da `queue_groups` (`eval_api.rs:1207`), que delega en la cola de producción con su tope ([`specs/project-docs`](../project-docs/spec.md), «La cola del refresco»), así que es el relleno de las tandas que corre el modelo sin memoria (`Tokens::new`, `index_cost.rs:129`) |
| `padded_sorted_all` | El mismo cálculo con todos los pasajes de la corrida en ese orden, los empates en el orden de la corrida, cortados en tandas de `EMBED_BATCH` |
| `count_seconds` | Cuánto llevó contar, tokenizando como el embedder: la estimación de lo que cuesta tokenizar dentro de `embed` |

El conteo MUST ser puro sobre largos ya medidos (sin tokenizer, sin disco): `padded`, `padded_sorted_in_doc`, `padded_sorted_queue` y `padded_sorted_all` se calculan sobre listas de largos por doc (`Tokens::new`, `index_cost.rs:129`). `padded` y `padded_sorted_in_doc` conservan su nombre, su tipo y su sentido: un archivo de resultados anterior a `padded_sorted_queue` sigue legible con `--diff`. Un doc con `EMBED_BATCH` pasajes o menos corre una sola tanda de ese tamaño, así que su relleno es el mismo en cualquier orden. Con una tanda incompleta, ordenar puede rellenar más: los cuatro campos MUST NOT acotarse entre sí, y los cocientes entre ellos pueden salir negativos.

`EvalEmbedder::real` (`eval_api.rs:573`) MUST conservar el recorder de su embedder (`eval_api.rs:580-583`) y `padded_ran` (`passage_tokens_ran`, `eval_api.rs:621`) MUST leerse de él. `embedder.batch_tokens` es un gauge (`Gauge`, `crates/clawg-core/src/metrics/recorder.rs:50`), que `Recorder::run()` (`recorder.rs:172`) no devuelve, así que se lee su `sum` de la ventana en curso (`Recorder::minute`, `:167`) con `role=passage`, la que en la evaluación nadie vacía. Nada de esto escribe en un `metrics.db`.

Una corrida en la que ningún pasaje salió de la memoria (`from_memo = 0`: con `--no-cache`, con la memoria vacía o con una que no tenía ninguno de sus textos) MUST avisar por stderr cuando `padded_sorted_queue != padded_ran` (`padding_warning`, `index_cost.rs:170`): cada pasaje corrió en el orden y las llamadas del refresco, que es lo que calcula `padded_sorted_queue`, y los dos números tienen que coincidir. El mensaje MUST nombrar los dos números. Con `from_memo > 0` el aviso no sale, porque `padded_ran` cuenta sólo lo que se embebió.

#### Escenario: relleno de una tanda
- GIVEN un doc de 3 pasajes de 10, 40 y 25 tokens
- WHEN se calcula
- THEN `real` es 75, `padded` es 3 × 40 = 120 y `padded_sorted_in_doc` es 120: es una sola tanda

#### Escenario: más de una tanda
- GIVEN un doc de 20 pasajes (`EMBED_BATCH` = 16) cuyos largos se alternan entre 10 y 100 tokens, empezando por 10
- WHEN se calcula
- THEN `real` es 1100, `padded` es 16 × 100 + 4 × 100 = 2000 y `padded_sorted_in_doc` es 16 × 100 + 4 × 10 = 1640

#### Escenario: ordenar puede rellenar más
- GIVEN un doc de 17 pasajes: 16 de 10 tokens y, al final, uno de 100
- WHEN se calcula
- THEN `padded` es 16 × 10 + 1 × 100 = 260 y `padded_sorted_in_doc` es 16 × 100 + 1 × 10 = 1610

#### Escenario: ordenar entre docs
- GIVEN tres docs: 3 pasajes de 10 tokens, 3 de 10 y 10 de 100
- WHEN se calcula
- THEN `padded` y `padded_sorted_in_doc` son 1060 y `padded_sorted_all` es 16 × 100 = 1600, una sola tanda con el más largo; si todos los pasajes miden lo mismo, los tres valen los pasajes por ese largo

#### Escenario: ventana de 512
- GIVEN un pasaje de 700 tokens
- WHEN se cuenta
- THEN aporta a lo sumo lo que la ventana deja (512, con los tokens especiales)

#### Escenario: sin pasajes
- GIVEN un corpus sin pasajes
- WHEN se calcula
- THEN todo vale 0

#### Escenario: ordenar con la cola
- GIVEN tres docs: uno de 16 pasajes de 5 tokens, otro de 8 de 10 y otro de 8 de 100
- WHEN se calcula
- THEN `padded_sorted_queue` es 16 × 5 + 16 × 100 = 1680: el primero llena el primer límite y va solo, y los otros dos comparten la segunda llamada, con los largos primero; `padded_sorted_in_doc` es 16 × 5 + 8 × 10 + 8 × 100 = 960 y `padded_sorted_all` es 16 × 100 + 16 × 5 = 1680

#### Escenario: los grupos son las llamadas
- GIVEN docs con pasajes `[3, 20, 5, 0, 5]`
- WHEN `queue_groups` y un refresco agrupan
- THEN dan los mismos grupos

#### Escenario: el aviso
- GIVEN una corrida con `from_memo = 0`, `padded_sorted_queue = 800` y `padded_ran = 900`
- WHEN termina
- THEN stderr avisa que difieren, nombra 800 y 900, y el archivo igual los lleva

#### Escenario: coinciden
- GIVEN `from_memo = 0`, `padded_sorted_queue = 800` y `padded_ran = 800`
- WHEN se evalúa el aviso
- THEN no hay aviso

#### Escenario: algo salió de la memoria
- GIVEN `from_memo > 0` y los dos números distintos
- WHEN se evalúa el aviso
- THEN no hay aviso

#### Escenario: el recorder
- GIVEN `EvalEmbedder` con un embedder de prueba que anota un gauge `embedder.batch_tokens` con `role=passage` y otro con `role=query`
- WHEN se pide `padded_ran`
- THEN suma sólo el de `passage`

**Tests:** `padding_of_a_batch_is_rows_times_the_longest`, `a_doc_over_embed_batch_runs_several_batches`, `one_batch_pads_the_same_in_any_order`, `sorting_can_pad_more_when_the_last_batch_is_short`, `sorting_keeps_ties_in_their_order`, `sorting_across_docs_batches_the_whole_run`, `an_empty_corpus_has_no_tokens`, `padded_sorted_queue_sorts_each_group_of_docs_together`, `the_padding_warning_compares_with_the_queue_padding`, `the_padding_warning_names_both_numbers` y `a_mismatch_between_computed_and_ran_padding_warns_only_when_nothing_came_from_the_memo` (puros, sin modelo) en `crates/clawg-eval/src/bin/rag-eval/index_cost.rs`; `a_results_file_with_an_index_block_still_diffs_against_an_old_one` y `a_results_file_without_an_index_block_still_diffs` en `docs.rs`; `queue_groups_are_the_calls_a_refresh_makes` en `crates/clawg-core/src/eval_api.rs`; `the_index_block_carries_the_tokens_of_a_real_run` en `docs.rs`; `a_passage_longer_than_the_window_counts_the_window`, `padded_ran_sums_only_passage_batches` y `the_real_embedder_keeps_its_recorder` (por `EvalEmbedder::of`, que recibe el recorder, porque `EvalEmbedder::real` necesita el modelo) en `crates/clawg-core/src/eval_api.rs`. Que `real` conserve su recorder lo cierra con el modelo la igualdad `padded == padded_ran` de «Índice de docs», en la baseline.

### IC7. El reparto por área

`rag-eval --docs` MUST repartir lo que mide en tres áreas según la ruta relativa de cada doc: `archive` si empieza con `openspec/changes/archive/`; si no, `code` para `DocKind::Code` y `docs` para el resto (Markdown y manifiestos). La decisión MUST ser pura (ruta y tipo) y MUST vivir en `rag-eval` (`area_of`, `crates/clawg-eval/src/bin/rag-eval/index_cost.rs:172`): producción MUST NOT nombrar `archive/` ni recibir un clasificador del lado de la evaluación que la cambie, y el refresco MUST NOT filtrar por área. El prefijo se compara con la ruta relativa con `/`, y `openspec/changes/archived/x.md` y `openspec/changes/archive.md` no cuentan como archivo.

`index.by_area.{docs,code,archive}` (`ByArea::of`, `index_cost.rs:242`) MUST llevar, para cada área: `docs` (docs reindexados), `passages`, `multi_batch_docs` (docs con más de `EMBED_BATCH` pasajes), `phases.{read,mask,split,lookup,embed,write}` (la suma de los docs del área) y `tokens.{real,padded,multi_batch_real,multi_batch_padded}`, donde `multi_batch_*` suman sólo los docs con más de `EMBED_BATCH` pasajes. `scan` no se reparte: es del recorrido entero. Tampoco la remoción de los docs que ya no están, que IC1 cuenta en `write` y no es de ningún doc. La suma de las tres áreas MUST dar los totales de `index.phases` menos `scan` (con `write` más la remoción igual a `index.phases.write`), `corpus.passages` e `index.tokens.{real,padded}`.

#### Escenario: la ruta decide
- GIVEN `openspec/changes/archive/2026-01-01-x/proposal.md`, `docs/a.md`, `Cargo.toml` y `crates/x/src/lib.rs`
- WHEN se clasifican
- THEN son `archive`, `docs`, `docs` y `code`

#### Escenario: un código bajo archive
- GIVEN `openspec/changes/archive/x/script.rs`
- WHEN se clasifica
- THEN es `archive`

#### Escenario: prefijos parecidos
- GIVEN `openspec/changes/archived/x.md` y `openspec/changes/archive.md`
- WHEN se clasifican
- THEN son `docs`

#### Escenario: las áreas suman el total
- GIVEN tiempos y largos por doc de las tres áreas
- WHEN se reparten
- THEN la suma de cada fase, de los pasajes y de los tokens por área da el total

#### Escenario: la remoción no es de ningún área
- GIVEN un refresco que borró docs que ya no están, con una remoción mayor que cero
- WHEN se reparte
- THEN el `write` de las áreas más la remoción da `index.phases.write`

#### Escenario: una tanda múltiple
- GIVEN un doc de 20 pasajes y uno de 3 en `docs`
- WHEN se reparten
- THEN `multi_batch_docs` vale 1 y `multi_batch_real` y `multi_batch_padded` suman sólo el de 20

**Tests:** `area_of_a_path_is_decided_by_its_prefix_and_kind` (tabla), `areas_add_up_to_the_totals`, `the_removal_of_docs_is_in_the_total_write_and_in_no_area` y `only_docs_over_a_batch_count_as_multi_batch` en `crates/clawg-eval/src/bin/rag-eval/index_cost.rs`; `production_never_names_the_archive`, en `crates/clawg-core/src/memory/project_docs/mod.rs`, busca el texto `archive/` en las fuentes del refresco, `crates/clawg-core/src/memory/project_docs/`, y falla si aparece.

### IC8. El bloque `index` del archivo de resultados y el informe

El archivo de `rag-eval --real --docs` (`DocsResults`, `crates/clawg-eval/src/bin/rag-eval/docs.rs:323`) MUST llevar un bloque `index` (`IndexBlock`, `index_cost.rs:295`) con:

- `build`: `debug` o `release` (`cfg!(debug_assertions)`);
- `machine`: `os`, `arch`, `avx2`, `avx512f`, `fma` y `threads`, los hilos de la sesión (`session_threads`, `embedder.rs:543`);
- `phases`: `scan`, `read`, `mask`, `split`, `lookup`, `embed` y `write`, en segundos, sumados sobre el refresco (IC1);
- `memo`: `used` (si se leyó una memoria utilizable), `from_memo` (pasajes que salieron de ella), `embedded` (pasajes que se embebieron; `from_memo + embedded` es `corpus.passages`) y `seconds` (lo que llevó leer y escribir la memoria, **fuera** de `index_seconds`);
- `tokens` (IC6) y `by_area` (IC7).

`index_seconds` y `corpus` MUST NOT cambiar de nombre, tipo ni de lo que miden. Ningún campo de `index` MUST llevar texto de un pasaje, de una pregunta ni una ruta; el bloque sólo lleva números, banderas y los nombres `debug`/`release`, el sistema y la arquitectura. Como la memoria no cuenta en `index_seconds`, `phases` suma a lo más `index_seconds` más el error de medir.

El informe por stdout (`render`, `docs.rs:238`) MUST nombrar el archivo de la memoria (o decir que no se usó, con `--no-cache`) y mostrar `index.memo` (`from_memo`, `embedded`, `seconds`) y las fases. Con `--fake`, `rag-eval` MUST seguir sin escribir archivo (`docs.rs:618`), el informe no muestra tokens ni memoria, y no se cuenta nada con el tokenizer.

`rag-eval --diff` (DQ4) MUST leer un archivo sin bloque `index` contra uno que lo tiene, en cualquier orden, y seguir sin comparar tiempos: `DocsFile` (`docs.rs:411`) no usa `deny_unknown_fields` y no tiene campos obligatorios de `index`.

#### Escenario: el bloque
- GIVEN una corrida real con memoria que sacó 30 de 100 pasajes de ella
- WHEN se arma el archivo
- THEN `index.memo` es `{ used: true, from_memo: 30, embedded: 70, seconds: … }`, `corpus.passages` es 100 y `index_seconds` no incluye `memo.seconds`

#### Escenario: sin memoria
- GIVEN una corrida con `--no-cache`
- WHEN se arma el archivo
- THEN `index.memo.used` es `false`, `from_memo` vale 0, `embedded` es `corpus.passages` y `seconds` vale 0

#### Escenario: sin texto ni rutas
- GIVEN un archivo armado con docs de rutas y textos reconocibles
- WHEN se serializa
- THEN ninguna cadena del bloque `index` contiene una ruta del corpus ni el texto de un pasaje

#### Escenario: lo de antes no se mueve
- GIVEN los resultados del mismo caso con y sin el bloque
- WHEN se comparan `index_seconds`, `corpus`, `aggregate` y `per_case`
- THEN tienen los mismos nombres y tipos

#### Escenario: `--diff` de un archivo viejo contra uno nuevo
- GIVEN A sin bloque `index` y B con él
- WHEN corre `rag-eval --diff A B` y `--diff B A`
- THEN compara las preguntas como siempre, no informa ningún tiempo y no falla

#### Escenario: el informe de stdout
- GIVEN una corrida real con memoria
- WHEN se imprime el informe
- THEN nombra el archivo de la memoria y muestra `from_memo`, `embedded` y las fases; con `--fake` no muestra tokens ni memoria

**Tests:** `the_index_block_reports_the_memo_and_the_phases`, `the_index_block_holds_no_text_and_no_path` (serializa y busca), `index_seconds_and_corpus_keep_their_shape`, `a_results_file_without_an_index_block_still_diffs`, `a_results_file_with_an_index_block_still_diffs_against_an_old_one`, `the_docs_report_names_the_memo_file` y `a_fake_run_reports_no_tokens_and_no_memo` (cadenas del informe) en `crates/clawg-eval/src/bin/rag-eval/docs.rs`; `the_areas_hold_no_path` en `index_cost.rs`; `docs_mode_with_the_fake_embedder_writes_no_file` en `crates/clawg-eval/tests/docs_mode.rs`.

## `rag-eval --lang-detect`: el detector de idioma

`rag-eval --lang-detect [--golden FILE]` MUST imprimir como JSON, sin cargar el modelo ni abrir un store, la matriz de confusión de `detect` ([`specs/storage`](../storage/spec.md) LP4) sobre las filas del corpus que traen `lang`: por idioma etiquetado, cuántas dio `en`, `es` e indeciso, en total y entre las de ocho palabras o más, y el porcentaje de aciertos, de cruces (el otro idioma) y de indecisos (`crates/clawg-eval/src/bin/rag-eval/lang_detect.rs`). MUST NOT imprimir ningún texto de fila.

La barra con la que se aceptó el detector: al menos 95 % de aciertos y a lo sumo 1 % al otro idioma sobre `golden-expanded.json`. Medido el 2026-10-22: 99,8 % de aciertos, ningún cruce y 0,2 % indecisas (3 filas en inglés sin ninguna palabra funcional) sobre 1.280 filas; 93,75 % en `golden.json` y `golden-cross.json`, ningún cruce ([verify](../../changes/archive/2026-10-23-language-preference/verify.md)).

**Test:** `lang_detect_counts_by_label` y `lang_detect_prints_no_text` (`lang_detect.rs`).

## `rag-eval --background`: medir a escala

```
rag-eval (--fake | --real) --background <snapshot> [--agent-view] [--golden <path>] [--tag <slug>] [--sweep-*]
```

Mide la búsqueda sobre un store real, con el golden encima. Las salidas son las de siempre (`main.rs`): un fondo inservible es una entrada que no se puede leer y sale con 1, sin un código propio.

### El fondo

`--background` MUST tomar la ruta de un snapshot de `clawg backup`, copiarlo como `memory.db` a un directorio nuevo del temporal del sistema y trabajar sólo sobre la copia (`copy_background`, `eval_api.rs`). El original MUST NOT abrirse ni escribirse, y la copia MUST borrarse al terminar, también ante un error. El corpus del golden, si lo hay, se siembra encima.

Antes de abrir la copia, en sólo lectura, MUST rehusar con salida 1 y la causa nombrada, sin escribir nada en el original ni en la copia:

- un snapshot con un `-wal` no vacío al lado, como `restore`;
- uno dañado o sin historia de clawg;
- uno de un esquema más nuevo que el del binario, o divergente (la regla de `clawg restore`);
- uno sin contrato de embeddings, o con un contrato que no es el del embedder de la corrida. `--fake` rehúsa así todo snapshot del modelo real.

No lo repara ni lo re-embebe: un store CLS se rehúsa diciendo que hay que abrirlo una vez con el daemon y respaldarlo de nuevo. Un snapshot de un esquema más viejo MUST migrarse en la copia, como lo abre el daemon.

`--background` junto a `--docs`, `--lang-detect`, `--fts-tokenizer`, `--follow-up`, `--audit` o `--lexical-only` MUST ser un error de uso (salida 1). `--fts-tokenizer` vacía `memory_fts` sin rellenarla, y las filas del fondo saldrían del canal léxico. Los `--sweep-*` MUST aceptarse, y `--agent-view` guarda el corpus por la ingesta encima de la copia.

Un hit del fondo MUST conservar su puesto en la lista ordenada, escrito `bg` y sin su id. Si se descartara, la esperada subiría por encima de cada hit del fondo. Sin `--background`, todo MUST medir igual que sin la bandera.

**Tests:** `background_parses` y `background_with_docs_is_a_usage_error`, con los otros modos (`cli.rs`); `a_background_run_leaves_the_snapshot_byte_identical`, `the_background_copy_is_removed_even_when_the_run_fails`, `a_run_without_background_measures_as_before`, `a_refused_background_exits_with_one_naming_its_cause` y `a_background_hit_ranked_first_keeps_its_place` (`main.rs`); `a_snapshot_with_a_nonempty_wal_is_refused_untouched`, `a_snapshot_of_another_embedding_contract_is_refused_untouched`, que cubre también uno CLS y uno sin contrato, `a_newer_schema_snapshot_is_refused`, que cubre también uno dañado y uno sin historia, `an_older_schema_snapshot_is_migrated_in_the_copy` y `an_evaluation_ingest_records_and_checks_its_embedding_contract` (`eval_api.rs`).

### Lo que el informe dice del fondo

El informe MUST llevar un bloque `background` con:

- la ruta dada y el sha256 del archivo;
- el contrato de embeddings;
- el esquema de y a (`schema`);
- la hora de la búsqueda (`searched_at_ms`);
- la composición de las filas vivas: por tipo, por agente, por idioma (`memory.lang`, con `null`), por `source`, con o sin proyecto, por proyecto (`by_project`, por nombre) y su ubicación (`placement`: cada `origin_project` con el nombre del proyecto en que quedó, o `null`, y sus filas). Sin `placement`, la ubicación de dos cortes no se puede comparar;
- en `golden_twins`, las refs del golden cuyo `content_hash` también está en el fondo. En agent-view se comparan antes de sembrar, porque la ingesta fusiona el gemelo con la fila del fondo (`EvalIngest::holding`).

Sin `--background`, el bloque MUST NOT aparecer.

El archivo de resultados MUST NOT llevar texto de filas del fondo, ids de fila ni `topic_key`. Los fondos, los casos y los resultados se escriben en `docs/eval/`, fuera de git. El tag del archivo MUST llevar los 8 primeros hex del sha256 del fondo (`bg-<8 hex>`), así que el ancla con y sin fondo del mismo día no chocan. Un archivo existente MUST NOT pisarse (salida 4).

**Tests:** `the_composition_counts_rows_without_text` (`eval_api.rs`); `the_report_describes_the_background_without_text`, `a_golden_row_also_in_the_background_is_named_a_twin` y `the_results_file_with_a_background_holds_no_stored_text` (`main.rs`).

### El alcance de producción

La búsqueda de evaluación MUST usar el alcance del daemon sin `sharing.json`: todos los agentes legibles (`Reach::AllBut` sin ocultos) y, si el caso lo nombra, su proyecto bajo el predicado de producción. Con proyecto, MUST leer las filas de ese proyecto, las sin proyecto y toda `user_preference`, y MUST NOT leer las de otro proyecto. Agent-view MUST mandar el proyecto del caso a `search` y a `context`. Sin `project` en el caso, la búsqueda va sin proyecto, como el ancla. Con un solo agente, el alcance del daemon ordena igual que `Reach::Own`.

Sobre un fondo, casi todo lo guardó otro agente, y la salida lo marca con `by <autor>`. Agent-view MUST reconocer esa marca en las líneas de `search_memory` (`parse_search_line`, que salta también la nota de filas compartidas en los dos idiomas) y en los encabezados de los hits de `recall_context` (`hit_text`, `agent_view/parse.rs`). Si no la reconociera, perdería esos hits.

**Tests:** `production_reach_reads_other_agents_and_unowned_rows`, `a_project_search_reads_its_own_unowned_and_every_preference` y `a_one_agent_store_ranks_the_same_under_the_daemons_reach` (`eval_api.rs`); `agent_view_sends_the_case_project_to_search_and_context` (`main.rs`); `a_hit_another_agent_saved_parses` y `a_context_hit_another_agent_saved_is_one_segment` (`agent_view/parse.rs`).

### La edad de una fila en agent-view

`EvalIngest::send` MUST tomar la edad de la fila (`age_days`) como `EvalStore::insert`. Una fila con `age_days` 300 queda con `created_at` 300 días antes de la corrida, no con la hora de la corrida.

**Test:** `eval_ingest_backdates_created_at` (`eval_api.rs`).

### Casos que citan su save por origen

`RetrievalCase` MUST aceptar `expected_origins`, opcional: una lista de `created_by_ref` (`engram:<sync_id>`). Se resuelve sólo entre las filas vivas con `source = 'import'`, porque una save nativa guarda ahí el id de su agente. La resolución MUST correr una vez por fondo, antes de medir (`resolve_cases`, `eval_api.rs`). Toma todas las piezas vivas de la save, su tipo, su idioma (`detect` si `lang` es NULL), su texto unido y si es el último resumen de su proyecto.

Un hit en cualquier pieza de la save citada MUST contar como esa esperada, y un hit del fondo que no está citado MUST NOT contar nunca. Agent-view encuentra la save por su texto unido, en cualquiera de sus piezas.

Reglas del caso:

- Un caso con `expected_origins` MUST tener `corpus_refs` y `expected_refs` vacías o ausentes, y MUST NOT tener `stale_refs`.
- Un caso `unanswerable` MUST tener `expected_origins` vacía. Uno de otra clase MUST tener `expected_refs` o `expected_origins` no vacía.
- La validación MUST fallar con salida 2 cuando un caso cita un origen sin `--background`, cuando un origen no tiene fila viva en el fondo (también si una reimportación dejó su save `superseded`) y cuando la lista mezcla esperadas por ref y por origen.
- Una clave desconocida sigue siendo error de parseo.
- Un golden sin `expected_origins` MUST medir igual que sin la clave, con el mismo `content_sha256`.

El bloque de similitud deja fuera los casos por origen.

**Tests:** `a_case_may_cite_its_expected_save_by_origin` y `an_origin_case_cannot_also_carry_corpus_refs` (`golden.rs`); `an_origin_without_a_row_fails_validation`, `an_origin_case_without_background_fails_validation`, `a_hit_on_any_piece_of_the_cited_save_counts`, `a_background_hit_not_cited_never_counts`, `a_golden_without_origins_measures_exactly_as_before` y `an_origin_case_is_found_in_any_piece_of_its_save` (`main.rs`); `an_origin_resolves_to_every_live_piece_of_its_save` y `an_origin_without_a_live_row_is_refused` (`eval_api.rs`).

### El proyecto de un caso

`RetrievalCase` MUST aceptar `project`, opcional: el nombre de un proyecto. `rag-eval` lo resuelve en cada fondo con `resolve_project`, sin crear: primero como id y después como el nombre de un único proyecto vivo, sin distinguir mayúsculas. Usa el id que resulte en ese fondo, pasado por `canonical`. El nombre es lo único que sirve para los casos sin fila esperada, y es el mismo en dos cortes que ubiquen las filas bajo el mismo proyecto. Los ids, en cambio, pueden diferir entre cortes.

El golden MUST ser inválido (salida 2) cuando:

- el nombre no lleva a ningún proyecto, o lleva a dos (ambiguo);
- lleva a un proyecto borrado;
- hay `project` sin `--background`;
- la save citada tiene filas fuera del alcance del proyecto del caso, de otro proyecto salvo `user_preference`.

Sin `project`, la búsqueda va sin proyecto. Un caso `unanswerable` puede llevar `project` igual que uno con respuesta, y entonces busca bajo ese proyecto.

**Tests:** `a_project_name_resolves_to_each_backgrounds_own_id`, `an_ambiguous_or_unknown_project_name_is_refused` y `an_expected_save_outside_the_case_project_is_refused` (`eval_api.rs`); `an_ambiguous_or_unknown_project_name_fails_validation`, `project_without_background_fails_validation`, `an_expected_save_outside_the_case_project_fails_validation` y `an_unanswerable_case_may_name_a_project` (`main.rs`).

### Informe por caso

Cada caso activo de `per_case` de una corrida con `--background` MUST llevar estos campos, sin cambiar el ranking. Salen sólo con fondo.

- `project`, el nombre que dio el caso, y `expected_type`, el `memory_type` de la save esperada. Si la esperada es un `session_summary`, también `expected_is_last_summary`.
- `top5_types`: el `memory_type` de cada hit del top 5.
- `decay_age_days`: alineada con `top5_types`, la edad que lee el decaimiento de cada hit, desde `last_accessed_at`.
- `best_cosine`: el máximo coseno crudo 1 − d²/2 entre los hits no exactos devueltos (`cosine_from_l2_unit`), sin decaimiento ni importancia. Vale 1 si una fila es igual a la consulta, y falta si todos son exactos.
- `score_gap_1_10`: el score del 1º menos el del 10º. Falta con menos de 10 hits.
- La pareja de idioma: el `query_lang` del caso y el `memory.lang` de la save esperada, o el detector si es NULL.
- `passes`: 1 o 2.
- `pool_survival`, `{requested, saves, eligible, expected_in_pool}`: lo que se pidió al pool de `memory`, las saves distintas que devolvió, las filas elegibles cuando la ventana volvió corta y si una fila de la save esperada estaba en el pool. `expected_in_pool` falta en un `unanswerable` y es falso si la esperada sólo llegó por el canal léxico.
- `short_pool`, con su causa.

Un caso `unanswerable` MUST llevar `best_cosine`, `score_gap_1_10` y `top5_types` en `retrieval.unanswerable`, sin entrar en las métricas ordenadas. Ningún campo lleva texto, ids de fila ni claves.

**Tests:** `a_case_reports_the_type_of_each_top5_hit`, `best_cosine_of_an_identical_row_is_one`, `a_case_reports_passes_pool_survival_and_decay_age`, `an_unanswerable_case_reports_its_distribution_apart`, `the_per_case_report_holds_no_stored_text_or_row_id` y `a_case_expecting_a_summary_says_whether_it_is_the_last_one` (`main.rs`); `the_gap_is_first_minus_tenth` (`report.rs`); `a_resolved_save_says_whether_it_is_the_last_summary_of_its_project` (`eval_api.rs`).

### Pool corto

El pool de KNN de `memory` pide 30 saves distintas (`SearchScope::all_default`). Un caso cuyo pool vuelve con menos, después de su reintento, MUST llevar `short_pool: true`. Ese caso MUST quedar fuera de los agregados de abajo, contado aparte en `short_pool_cases` por causa, y MUST seguir en `per_case` y en las métricas generales.

`short_pool_cause` MUST ser:

- `scope`, cuando las filas elegibles del alcance son menos de 30;
- `crowded`, cuando no lo son pero la ventana de vec0 volvió tapada.

Se cuenta el pool devuelto y no las saves alcanzables por una razón: todo proyecto lee las filas sin proyecto y toda `user_preference`, así que ningún alcance de un fondo real baja de 30 saves alcanzables. Contadas así nunca dispararía, y el crowding pasaría sin verse. El pool devuelto sale del `KnnOutcome`, que `search_all_memories_with_scoring` entrega como dato (`MemoryPool`), sin ninguna consulta de más.

**Tests:** `the_memory_pool_counts_saves_and_reports_its_eligible_rows` (`search.rs`); `a_case_whose_pool_returns_fewer_than_thirty_saves_is_a_short_pool` (`main.rs`); `a_crowded_window_is_told_apart_from_a_small_scope` y `short_pool_cases_stay_out_of_the_weight_aggregates` (`report.rs`).

### Agregados

`retrieval.scale` MUST agregar, sobre los casos que no son `short_pool` y como lógica pura sobre `per_case`:

- en los casos que no piden un resumen, los lugares del top 3 por tipo (`top3_by_type`), junto a la proporción de filas de cada tipo;
- las distribuciones de `best_cosine` y de `score_gap_1_10` (n, p5, p25, p50, p75, p95), con y sin respuesta, por pareja de idioma y por partición;
- `short_pool_cases`.

**Tests:** `top3_places_by_type_against_row_share` y `distributions_split_by_answered_pair_and_partition` (`report.rs`).

### `--diff` sobre un fondo

`--diff` MUST comparar una corrida con `--background` y otra sin, e informar los casos movidos por pareja como siempre. Un golden de otra corrida, con distinto `content_sha256`, sigue sin ser comparable.

El decaimiento lee el reloj al buscar, así que las dos corridas de una comparación sobre un mismo fondo deben ser del mismo día. Nada lo fuerza, pero `--diff` MUST imprimir el sha256 y `searched_at_ms` de cada lado. Si los dos leyeron el mismo fondo con más de 24 h entre medio, MUST imprimir además un aviso que nombra las dos horas. El aviso no cambia el código de salida: `--fail-on-regression` sigue mirando sólo las métricas.

**Tests:** `diff_compares_an_anchor_run_with_and_without_background` y `a_diff_over_one_background_a_day_apart_warns` (`diff.rs`).

## Banco de rendimiento del daemon

```
cargo test -p clawg-cli --test integration -- --ignored --nocapture perf_bench::
perf-bench diff FIRST SECOND [--fail-on-regression]
```

Un banco que se repite igual en la próxima versión: el store, la carga y el calendario salen de una semilla, así dos corridas en una máquina difieren sólo por el código. Es el test `#[ignore]` `bench` de `crates/clawg-cli/tests/perf_bench.rs` (CI nunca lo corre; las pruebas de sus partes puras corren con la suite), y el `diff` es el binario `perf-bench` de `clawg-eval` (`crates/clawg-eval/src/bin/perf-bench/`). Las rutas sin prefijo de esta sección son de esos dos lugares.

### El banco

`bench` MUST arrancar el binario de la suite con `serve --profile dev --port 0`, un home temporal (`CLAWG_TEST_HOME`) y `CLAWG_TEST_EMBEDDER=fake`, en Linux, Windows y macOS, y MUST terminarlo por su propio handle al final, falle o no. Lo configuran, por una función pura (`Config::from_vars`), `CLAWG_BENCH_ROWS` (de 1 a 1 000 000, 10 000 por defecto), `CLAWG_BENCH_SEED` (74), `CLAWG_BENCH_TAG` (minúsculas, dígitos y guiones) y `CLAWG_BENCH_MODEL_DIR`; un valor inválido falla nombrando la variable antes de arrancar nada. Con `CLAWG_BENCH_MODEL_DIR`, un directorio de datos, MUST copiar su `models/` al home temporal y arrancar sin el embedder falso: el daemon verifica los archivos contra sus SHA-256 como en cualquier arranque. Un directorio sin `models/` MUST fallar antes de arrancar, y el banco MUST NOT leer un perfil que no se le nombró.

**La siembra.** El banco MUST sembrar con un export `clawg-memories` armado con los tipos de `portability::format` y mandado a `POST /v1/import`, y MUST fallar si el import no inserta todas las filas o declara alguna inválida. Para la misma semilla, filas y hora el export es el mismo byte a byte (`seed_export`, SplitMix64): cuatro agentes, tres proyectos con su línea `project` y un cuarto de las filas sin proyecto, alrededor de una décima `superseded` (por la fila siguiente, causa `revision`) y una vigésima borrada, textos de 12 a 40 palabras de 64 frecuentes con sesgo hacia las primeras y, una palabra de cada 25, un identificador `identN` de `filas / 20` posibles. Las consultas (dos a cuatro palabras frecuentes, un tercio con identificador), los textos de los saves (únicos; 40 palabras para un pedazo, `96 + 72 × (n − 1)` para n con el tokenizer falso, a lo sumo 64 KiB) y el corpus de docs (400 archivos Markdown de ocho secciones) MUST salir de la misma semilla.

**La carga.** Cada petición MUST salir en el instante que le da su tasa, en una tarea propia, y su latencia MUST contarse desde ese instante hasta la respuesta completa (lazo abierto, sin omisión coordinada); una respuesta que no es 2xx o un error de transporte es un fallo y no una muestra. Varios flujos a la vez se intercalan por el que vence antes, el primero de la lista ante un empate (`earliest`). Antes de medir, el daemon MUST quedar 5 s sin peticiones y recibir unas de calentamiento que no cuentan. Las tasas son las que un build debug atiende con 10 000 filas sin que la cola crezca.

| Escenario | Petición | Tasa y cantidad |
|---|---|---|
| `search` | `POST /v1/search`, `limit` 10 | 5/s, 100 |
| `context` | `POST /v1/context` con consulta | 3/s, 60 |
| `session_start` | `POST /v1/context` sin consulta, como el hook | 3/s, 60 |
| `save_1`, `save_10`, `save_100` | `POST /v1/memories` de 1, 10 y 100 pedazos | 5/s, 60; 0,5/s, 20; 1/15 s, 4 |
| `{flujo}_during_{fondo}` | `search` (5/s), `context` (2/s), `session_start` (1/s) y `save_1` (1/s) a la vez, mientras corre el fondo | hasta que el fondo termina |

Los fondos son un save de 100 pedazos y `POST /v1/backup`, que se repiten hasta cubrir 10 s (cada snapshot se borra en cuanto se escribe), y el primer refresco del índice de docs del corpus, lanzado con `POST /v1/projects` e `index_docs`, que termina cuando `docs.refresh.duration` de `GET /v1/metrics` cuenta uno más.

**El archivo.** Al final el banco MUST escribir `docs/eval/results/{fecha UTC}-{fake|real}-perf-bench-{filas}[-{tag}].json`, fuera de git, y MUST NOT reemplazar uno existente (falla antes de arrancar). Lleva `format` (`clawg-perf-bench`), `version` (1), `clawg`, `build` (`debug` o `release`), `embedder` (`fake` o `real`), `machine` (`os`, `arch`, `threads`), `started_at_ms`, `store` (`rows`, `seed`, `seed_seconds`, `by_state` del import, `docs_files` y `GET /v1/stats`), `process` (`cpu_idle_ratio` y `cpu_load_ratio`, CPU del proceso del daemon sobre tiempo de reloj sin dividir por núcleos; `rss_peak_bytes`; `private_peak_bytes`, sólo Windows; leídos por su pid: `/proc/<pid>/stat` y `status` en Linux, `GetProcessTimes` y `GetProcessMemoryInfo` en Windows, `null` en otro sistema), `scenarios[]` (`name`, `rate_per_s`, `sent`, `failed`, `background_seconds` y `background_runs` en los de fondo, `summary` con `count`, `mean_us`, `p50_us`, `p95_us`, `p99_us` y `max_us` por rango más cercano, y `samples_us`, las muestras crudas) y `metrics` (los histogramas de la ejecución de `GET /v1/metrics` sin `buckets`, y los gauges `embedder.*` del minuto). Ningún campo lleva el texto de una memoria. El banco MUST fallar después de escribir el archivo si algún escenario tuvo fallos.

**Tests:** `the_config_reads_its_defaults_and_refuses_what_it_cannot_use`, `the_seeded_store_is_the_same_for_a_seed_and_another_for_another`, `the_seeded_store_is_an_export_the_import_reads_whole`, `rows_share_frequent_words_and_few_share_an_identifier`, `queries_and_saves_repeat_for_a_seed`, `a_save_has_the_words_of_its_pieces_and_fits_the_content_limit`, `the_docs_corpus_repeats_for_a_seed`, `requests_leave_at_a_fixed_rate`, `streams_send_in_the_order_their_requests_fall_due`, `a_quantile_is_the_nearest_rank`, `the_date_of_a_file_is_utc`, `a_result_file_is_never_replaced`, `the_cpu_of_a_process_is_read_after_its_command` (`perf_bench.rs`).

### `perf-bench diff`

MUST leer los dos archivos y rechazar con salida 1 uno que no sea `clawg-perf-bench` versión 1 o no se pueda leer; argumentos inválidos son la salida 2. Para cada escenario de los dos MUST dar `n` de cada lado, el p50 y el p95 por rango más cercano, el cambio relativo de los dos (segundo sobre primero, menos uno) con un intervalo bootstrap percentil del 95 % (4 000 remuestreos, cada lado con reemplazo por su cuenta, semilla fija: los mismos dos archivos dan siempre la misma salida), y el valor p bilateral de Mann-Whitney U (aproximación normal, corrección por empates y de continuidad), que se lee pero no decide. El veredicto (`verdict`, `diff.rs`):

| Veredicto | Condición |
|---|---|
| `slower` | la segunda corrida tiene más fallos que la primera, o el p95 subió más del 20 % y el límite inferior del intervalo es mayor que cero |
| `faster` | el p95 bajó más del 20 % y el límite superior es menor que cero |
| `too few samples` | menos de 40 muestras de algún lado (los fallos nuevos deciden igual) |
| `no change` | el resto |

MUST avisar (`warning:`) cuando las corridas difieren en `build`, `embedder`, `machine`, `store.rows` o `store.seed`, y nombrar cada escenario que está en una sola. Con `--fail-on-regression` MUST salir con 6 si algún escenario es `slower`.

#### Escenario: la misma corrida dos veces
- GIVEN un archivo comparado consigo mismo
- WHEN se calcula el diff
- THEN no hay avisos, cada escenario es `no change` y el valor p de rangos es 1

**Tests:** `a_quantile_is_the_nearest_rank`, `erfc_matches_known_values`, `mann_whitney_matches_a_value_computed_by_hand`, `mann_whitney_sees_no_difference_between_equal_samples`, `mann_whitney_sees_a_shift_of_the_whole_distribution`, `the_bootstrap_is_deterministic_for_a_seed`, `the_same_distribution_gives_an_interval_around_zero`, `a_slower_run_gives_an_interval_above_zero`, `an_empty_side_or_a_zero_quantile_is_no_change` (`stats.rs`); `the_verdict_needs_the_threshold_and_an_interval_without_zero`, `the_same_run_twice_is_no_change`, `a_slower_scenario_is_a_regression`, `what_differs_between_the_runs_is_named`, `a_result_file_is_read_by_its_format_and_ignores_what_it_does_not_compare` (`diff.rs`); `diff_takes_two_files_and_the_flag`, `anything_else_is_refused` (`main.rs`).

## Baseline medida

Estas cifras no son tests de `cargo`: se miden a mano con `rag-eval --real`, que necesita el modelo. La medición completa está en el [`verify.md` archivado](../../changes/archive/2026-10-12-eval-golden-expansion/verify.md#medición-rag-eval---real). Las cifras de la semilla 7 de abajo son de antes de [long-save-context](../../changes/archive/2026-10-14-long-save-context/proposal.md); el set actual tiene 1.040 filas y 124 casos. Todas son, además, de antes del pooling mean ([`specs/storage`](../storage/spec.md)): los vectores eran CLS y el piso de coseno 0,8793, así que no se reproducen con el embedder de hoy.

### Ancla de regresión

Medir con `rag-eval --real` el `golden.json` actual, sin filas sintéticas, MUST reproducir R@1 0,4348, R@5 0,6522, R@10 0,8478, MRR 0,5524 y nDCG@10 0,6215 (n = 46, todo `natural`), con el pooling mean y el piso de coseno 0,79 que se entregan hoy ([`specs/retrieval`](../retrieval/spec.md), «El piso de coseno»). Medido en Windows el 2026-10-15 sobre `fc0606d`, en `docs/eval/results/2026-10-15-real-project-indexing-tip-anchor.json`. Un cambio que toque el ranking compara contra ese archivo con `--diff`.

Reproducido el 2026-10-15 sobre `210c692`, al archivar eval-rigor, en `2026-10-16-real-eval-rigor-tip-anchor.json` (`rag-eval` fecha los archivos en UTC). El `content_sha256` es el mismo (`d2d9d732…`), y el `--diff` contra el anterior no mueve ningún caso en ninguna métrica. El archivo nuevo trae además lo que el anterior no tiene:

- `hits`: hits@5 estricto 30/46 = 0,6522 [0,508, 0,773], igual al parcial porque cada caso espera una sola fila;
- `by_split`: calibración, 33 casos con R@5 0,6667; prueba, 13 con R@5 0,6154.

Los dos archivos sirven de ancla, pero para leer `by_split` hace falta el nuevo.

Reproducido de nuevo el 2026-10-17 sobre `fed1e3f`, al archivar english-recall, en `2026-10-17-real-english-recall-base.json`, con el golden ya etiquetado por pareja (`content_sha256` `363d3e08…`: cambia sólo por las etiquetas). Contra el de eval-rigor, el `--diff` no mueve ningún caso en `retrieval` ni en `similarity`, y las 46 listas rankeadas son idénticas caso por caso. Para leer `by_pair` hace falta este archivo.

### Piso léxico

`rag-eval --real --lexical-only` sobre el mismo `golden.json`, el 2026-10-15 y sobre `210c692` (`2026-10-16-real-lexical-only.json`), da R@1 0,3478, R@5 0,5000, R@10 0,5000, MRR 0,4040 y nDCG@10 0,4279. En inglés R@5 es 0,2727 y en español 0,7083. Contra el ancla:

| Métrica | Mejores con el piso | Peores con el piso | p |
|---|---|---|---|
| R@10 | 0 | 16 | < 0,0001 |
| MRR | 6 | 21 | 0,0059 (media −0,1485 [−0,2643, −0,0333]) |
| R@5 | 3 | 10 | 0,0923 |

El ranking completo es mejor en R@10 y en MRR. En R@5 la diferencia no se distingue con 46 casos. El número absoluto de un cambio de ranking se lee contra este piso.

La referencia anterior, R@5 0,7826 y MRR 0,5979, era con vectores CLS y el piso 0,8793, y el código de hoy ya no la puede reproducir. La baja la trajo el pooling mean y es toda de las consultas en inglés: en español R@5 pasa de 0,875 a 0,833 y MRR de 0,7153 a 0,7167; en inglés R@5 cae de 0,6818 a 0,4545 y MRR de 0,4698 a 0,3733. Se aceptó al archivar project-indexing ([`verify.md`](../../changes/archive/2026-10-15-project-indexing/verify.md)). english-recall mostró que esa baja es del cruce de idiomas ([Por pareja](#por-pareja)).

### Por pareja

Sobre el ancla de 2026-10-17 (`2026-10-17-real-english-recall-base.json`), con el golden etiquetado por la regla de [Idioma de la consulta](#idioma-de-la-consulta). Intervalos de Wilson al 95 %:

| Pareja | n | `similarity` R@5 | `similarity` R@10 | `retrieval` R@5 | `retrieval` R@10 | `retrieval` MRR |
|---|---|---|---|---|---|---|
| `es>es` | 20 | 18/20 [0,699, 0,972] | 19/20 | 18/20 | 19/20 | 0,7800 |
| `en>en` | 7 | 6/7 [0,487, 0,974] | 6/7 | 6/7 | 7/7 | 0,7083 |
| `es>en` | 19 | 6/19 [0,154, 0,540] | 11/19 | 6/19 | 13/19 | 0,2555 |

Agent-view (`2026-10-17-real-english-recall-base-agent-view.json`, el mismo `search_memory` 36/46 a 764,0 tokens y `recall_context` 39/46 a 1.086,4 que la baseline de agent-view, sin ningún caso movido):

| Pareja | n | `search.found` | `context.found` |
|---|---|---|---|
| `es>es` | 20 | 19/20 | 19/20 |
| `en>en` | 7 | 6/7 | 7/7 |
| `es>en` | 19 | 11/19 | 13/19 |

Un golden aparte, `docs/eval/golden-cross.json` (`6a04ea4b…`, fuera de git), cruza cada fila con una consulta en el otro idioma, sin identificadores ni nombres propios: `en>es` da R@5 21/22 [0,782, 0,992] en `similarity` y `es>en` 19/26 [0,539, 0,863] (`2026-10-17-real-english-recall-base-cross.json`).

La brecha de `es>en` es del cruce: con la consulta traducida al inglés, sus 19 casos pasan de R@5 6/19 a 19/19 en `similarity` (13 a 0, p = 0,000244), y con la fila traducida al español, a 18/19 (12 a 0, p = 0,000488). Ningún prefijo de E5 la cierra (`"passage: "` en las filas da 5/19; sin prefijos, 4/19), ni un piso de coseno, ni el canal léxico (2/19 solo). Por eso el ranking y el embedder no cambiaron. Detalle en el [`verify.md` archivado](../../changes/archive/2026-10-17-english-recall/verify.md#veredicto).

### Set de la semilla 7

`golden-mine synth --seed 7` con valores por defecto da 1028 filas y 112 casos (sha256 `6312586c…d228c`). Es la baseline de los cambios que dependen de este, como lexical-fusion.

| Subconjunto | n | R@5 | MRR | nDCG@10 |
|---|---|---|---|---|
| global | 112 | 0,5387 | 0,3925 | 0,4760 |
| natural | 46 | 0,3696 | 0,2194 | 0,2713 |
| lexical | 30 | 0,4333 | 0,3825 | 0,5214 |
| multi_ref | 12 | 0,7778 | 0,7465 | 0,7686 |
| high_importance | 12 | 1,0000 | 0,7292 | 0,7968 |
| low_importance | 12 | 0,7500 | 0,3898 | 0,5342 |

Set expandido (`golden-expanded.json`, sha256 `855c64b9…`, fuera de git): 1.280 filas y 154 casos, con `lexical_related` (30). Con `all_hit_rate` en agent-view, `lexical_related` pasa de 0,00 (0/30) a 0,70 (21/30) con el corte de [memory-rank-fusion](../../changes/archive/2026-10-17-memory-rank-fusion/proposal.md). El umbral de 0,90 no se cumple: el corte ya no oculta ninguna fila de ese subconjunto, y las 13 relacionadas que faltan rankean debajo de la décima línea, el límite por defecto de la búsqueda. Lo que resta es ranking, fuera de ese cambio. Las salidas de `search_memory` de los demás subconjuntos no cambian. Detalle en el [verify.md archivado](../../changes/archive/2026-10-17-memory-rank-fusion/verify.md#u1).

### Criterio de salida

| # | Condición | Resultado medido |
|---|---|---|
| C1 | El ancla se reproduce | Cumplido |
| C2 | `lexical`: R@5 <= 0,70 | Cumplido (0,4333; es `B` de lexical-fusion) |
| C3 | `multi_ref`: R@5 y nDCG@10 <= 0,90 | Cumplido (0,7778 / 0,7686) |
| C4 | MRR de `high_importance` y de `low_importance` <= 0,90; high − low >= 0,15 por defecto, y \|high − low\| <= 0,05 con `--sweep-imp 1.0:1.0` | No cumplido: 0,3394 por defecto, −0,0729 aplanada. Aceptado |
| C5 | En `natural`, ningún intruso sintético en más del 10 % de los casos | No cumplido: `s-lex-19-0` en el 13,0 %. Aceptado |

Además se anota, sin umbral: con el canal léxico en 20 frente a 0, **0 de 112** casos cambian de ranking.

Si una condición falla, el resultado MUST registrarse tal cual; los umbrales MUST NOT ajustarse después de medir. C4 y C5 quedaron aceptados por decisión del usuario, sin mover umbrales ni iterar el generador.

### Detector de contradicciones

`conflict-eval --real` sobre `711b02e`, el 2026-10-18 (`docs/eval/results/2026-10-18-real-conflict-eval-final.json`):

| Clase | Candidata | Escalada |
|---|---|---|
| contradicción | 30/30 | 10/30 |
| actualización | 15/15 | 4/15 |
| reformulación | 14/15 | 4/15 |
| complemento | 6/20 | 2/20 |
| distinto | 0/30 | 0/30 |

- Flujo de las specs (440 saves `semantic_fact`): 1,95 candidatas por save y 3 saves con un par escalado, el 0,7 % (Wilson 0,2–2,0 %). La compuerta pasa.
- Flujo de un store real de 172 saves con sus tipos (`--flow`): 11,0 % de saves con un par escalado (7,2–16,6 %); con sus 24 notas de estado guardadas como `architectural_decision` reetiquetadas como `semantic_fact`, 5,2 % (2,8–9,6 %).

Sobre el cambio tal como se mezcló (`e041ee6`), el flujo de las specs daba 23,4 % y fallaba: el corte del identificador (`IDENTIFIER_ESCALATE_BELOW`) y la regla de los dos lados protegidos ([`specs/disputes`](../disputes/spec.md)) se eligieron después, mirando esos mismos flujos, así que estos números no los confirman sobre datos nuevos. El detalle está en el [verify](../../changes/archive/2026-10-18-conflict-candidates/verify.md#modelo-real-2026-10-18) del cambio.

### Revisiones por clave

`revision-eval` con el modelo real, el 2026-10-21 en Windows. El detalle y los veredictos contra los umbrales de la propuesta están en el [verify](../../changes/archive/2026-10-21-revision-eval/verify.md) del cambio.

- **`chains`**, sobre el set versión 1 (`fcc21149…`, 40 cadenas, 56 transiciones, 684 distractores; `docs/eval/results/2026-10-21-real-revision-eval-chains.json`):
  - Sin clave, ninguna cadena queda con una sola versión viva (96 vivas). Con clave y en el control, una en cada una.
  - Transiciones sin clave: 28 escaladas (50 %), 14 `pending` y 14 sin marca (25 %, Wilson 15,5–37,7 %: 6 bajo el piso, 7 sobre el umbral y 1 fuera del pool). La vieja aparece arriba de la nueva en 35, y quedan sin marca o arriba 40 de 56 (71,4 %, 58,5–81,6 %).
  - Contra el control, M2 no pasaba: `en-repo-layout` bajaba de 7 a 9 en `recall_context` con clave, y `en-test-names` de 2 a 3. Ninguna versión vieja aparece con clave.
  - Revisado el 2026-10-22 en revision-recheck (70), con clawg 0.45.0 y 702 distractores, en tres corridas (`2026-10-22-real-revision-eval-chains-recheck.json`, `…-recheck-fts.json` y `…-recheck-order.json`). Quitar los vectores de las 84 filas `superseded` (`keyed_bare`), quitar también su texto de `memory_fts` (`keyed_unindexed`) y guardar el control por rondas no movió ninguna posición: las dos cadenas siguen igual.
  - Contra `keyed_unindexed`, el contrafáctico desde 70, M2 pasa: las 40 cadenas en el mismo puesto (`2026-10-22-real-revision-eval-chains-recheck-m2.json`, `m2`). Contra el control sigue en 38 de 40 (`m2_control`).
  - Sobre el fondo de un export de prod, con 393 saves por brazo y 207 filas `superseded` en el brazo con clave (`…-recheck-bg.json`):
    - M2 pasa, 40 de 40, y contra el control da 39 de 40.
    - M1 y las posiciones en `search_memory` no cambian. Los temas del set quedan lejos del contenido del store, así que el fondo suma volumen pero no densidad alrededor de ellos.
    - En `recall_context` la última versión no aparece en ninguna cadena: el workspace, LAST SESSION y ACTIVE CONFLICTS ocupan el presupuesto de 8.000 bytes, y el recorte saca todos los hits. La mitad de contexto de M2 coincide, entonces, sin informar nada. Medido antes de [context-hit-room](../../changes/archive/2026-10-22-context-hit-room/proposal.md), que les reserva a los hits de una consulta un cuarto del presupuesto; esta corrida no se repitió después.
  - Mostrar la clave cuesta +45,1 tokens de media en `search_memory` (las claves que hoy muestra) y +54,5 en `recall_context` reescrito. Con todas las filas con clave, la cota de arriba es +85,1 y +111,0. Ningún prompt pasa de 8.000 bytes. La clave cuesta 236 tokens fijos por sesión, y la línea de aviso, 34.
- **`store`**, sobre un export de 397 saves (`2026-10-21-real-revision-eval-store.json`):
  - El aviso dispara en 154 de los 220 saves sin clave de un tipo que afirma, y 76 de ellos son revisiones (49,4 %, 41,6–57,2 %).
  - La prevalencia es del 38,1 %, con cota inferior de 36,2 %, y el aviso cuesta 13,19 tokens de media por save.
  - Las etiquetas son del dueño del store en 5 de los 204 pares, y de un agente en los demás. Con una lectura estricta de la regla, el agente dio 32 revisiones en vez de 80.
  - El veredicto del aviso es provisional hasta que se compruebe en casos reales con el criterio de la propuesta de topic-key-warning (68), fijado en revision-recheck (70) antes de etiquetar. Se mide sobre los pares que el producto marca al disparar (`memory_conflict.topic_key_warned`), porque un save que siguió el aviso ya no se distingue en el export de uno que nació con clave. El umbral es relativo a la prevalencia (razón de verosimilitud positiva ≥ 2), con tres salidas sobre la cota de Wilson y hasta 200 pares marcados.

### A escala

Medido con el modelo real el 2026-10-28 y el 2026-10-29, sobre dos cortes del mismo historial (`docs/eval/backgrounds/`, fuera de git): `old-cut.db`, un respaldo del perfil dev (`b7edae9d…`, 51.998 filas vivas, V24 migrado a V31 en la copia), y `new-cut.db`, una reimportación de `engram export --all` en un home aislado (`180b9862…`, 54.731 filas, V31). El detalle está en el [verify](../../changes/archive/2026-10-29-ranking-at-scale/verify.md) del cambio.

- **El ancla de 46 a escala:** R@5 0,652 sin fondo, 0,348 sobre el corte viejo y 0,326 sobre el nuevo. En los dos casos, 14 y 15 casos empeoran y ninguno mejora (p = 0,0001).
- **El set minado** (`docs/eval/golden-mined.json`, fuera de git): 89 consultas en español con respuesta (`es>es` 47, `es>en` 42), que citan su save por origen, y 23 sin respuesta. Se validaron una por una con el dueño del historial.
  - Sobre el corte nuevo y el viejo, R@5 da 0,517 y 0,528, y en agent-view `search.found` da 0,629 y 0,663, y `context.found`, 0,629 y 0,640. `--diff` no distingue los cortes.
  - Ninguna búsqueda sin respuesta devolvió una lista vacía (0/23).
  - Hay 13 y 26 casos de pool `crowded`.
- **Los resúmenes de sesión no inundan cuando hay respuesta.** En calibración, sobre el corte nuevo, ocupan el 7,1 % del top 3 en los casos que no piden un resumen, contra el 11,7 % de las filas. En los casos sin respuesta ocupan el 33,3 %.
- **Ni el coseno del mejor hit ni el hueco separan las consultas con y sin respuesta.** Las sin respuesta van de 0,854 a 0,891 de coseno, y las con respuesta arrancan en 0,851. Abstener en 15 de 18 sin respuesta cuesta 19 de 63 con respuesta.

### Índice de docs

Medido con el modelo real el 2026-10-31 en Windows (16 hilos, AVX2, AVX-512F y FMA), sobre 740 docs y 18 249 pasajes (2 saltados y 1 fuera por citar las preguntas), con `rag-eval --real --docs`. D: build debug y memoria vacía; R: build release y `--no-cache`. Ninguna de las dos usó vectores de la memoria (`from_memo = 0`). El detalle está en el [verify](../../changes/archive/2026-10-31-docs-index-cost/verify.md#corridas-reales) del cambio.

- **Tiempo:** `index_seconds` 1601,5 s en D y 1951,2 s en R. La suma de `index.phases` da `index_seconds` (diferencia menor a 0,01 %).
- **`phases.embed`:** 1526,3 s en D (95,3 % de `index_seconds`) y 1935,0 s en R (99,2 %). El de R es un 26,8 % más lento aunque sea release, y la inferencia corre en la misma biblioteca nativa en los dos builds; la carga de la máquina no se midió, así que una diferencia de ese tamaño entre dos corridas sueltas no se lee como mejora ni como regresión. Las demás fases de R suman 16,2 s (`mask` 0,8 s, `split` 12,0 s, `write` 3,0 s).
- **Tokens:** `real` 5 645 075 y `padded` 8 467 287, igual a `padded_ran` en las dos corridas (el relleno es 1,50 × lo real). Ordenado por largo, `padded_sorted_in_doc` baja a 7 023 477 y `padded_sorted_all` a 5 648 371.
- **Memoria:** D la llenó con un archivo de 28 608 248 bytes (18 245 entradas de 1568 bytes más 88 de cabecera y checksum: 4 textos repetidos) y `memo.seconds` 1,35 s; R no la tocó (mismo SHA-256, tamaño y fecha).
- **Por área en R:** `archive` 42,8 % de `phases.embed`, `code` 41,3 % y `docs` 15,9 %.
- `--diff` de D contra R no mueve ninguna pregunta del golden de docs, así que la memoria no cambia qué vector va con qué pasaje con el modelo real.

El orden y la cola con que el refresco embebe ([`specs/project-docs`](../project-docs/spec.md), «La cola del refresco») se midieron el 2026-10-31 y el 2026-11-01 en la misma máquina, con `rag-eval --real --docs --no-cache` en release, alternando la base y el paso, sobre un corpus congelado de 772 docs y 18 885 pasajes (el orden por doc) y de 787 docs y 19 278 pasajes (la cola). El detalle, con las condiciones y los umbrales fijados antes, está en el [verify](../../changes/archive/2026-11-01-docs-index-speed/verify.md) del cambio:

| | `tokens.padded_ran` | `phases.embed` | vectores con otros bits |
|---|---|---|---|
| ordenar dentro de cada doc | −16,9 % | −12,6 % y −12,7 % en los dos pares limpios | 0 de 4799 |
| la cola con `QUEUE_PASSAGES` = 512 (contra lo anterior) | −17,8 % | −26,1 %, −25,2 % y −25,2 % en los tres pares | 0 de 5293 |

- **Sin movimientos en la calidad.** `--diff` de la base contra el paso no mueve ninguna pregunta en ninguno de los pares (0 mejores y 0 peores en Hit@1, Hit@3, Hit@5 y MRR@10), y `tokens.padded_ran` es igual a `padded_sorted_in_doc` en el paso de la primera medición y a `padded_sorted_queue` en el de la segunda, sin aviso.
- **El tope.** 512 es el menor tope cuya reducción prevista del tiempo de `embed` llega a 0,18 (0,1905) con una llamada de a lo sumo 16 MiB de textos retenidos (2,2 MiB), según una cuenta sin modelo sobre los largos del corpus: recupera 0,907 del ahorro de tokens rellenados que daría ordenar todo junto. La medición lo confirmó: 0,9073.
- **Memoria.** El pico privado de un daemon dev que indexa el corpus baja un 9,4 % (1312,6 frente a 1448,5 MiB). La explicación más probable, que no se midió por separado, es que los largos se cuentan de a una tanda y no con todas las codificaciones de un doc a la vez.
- **Dónde gana.** Más en `archive` (−37 % a −39 % de `embed`), con muchos docs chicos que antes corrían cada uno su tanda incompleta, que en `code` (−13 % a −14 %), cuyos pedazos tienen un tope de caracteres y ya rellenaban poco.

La calidad, medida el mismo día en `5136a4e` con un build debug y la memoria, sobre las 40 preguntas del golden (DQ5), 762 docs y 18 646 pasajes, con 1 doc fuera por citar las preguntas (`2026-10-31-real-docs-dq-base3.json`; el detalle, en el [verify](../../changes/archive/2026-10-31-docs-search-quality/verify.md) de docs-search-quality):

| | Hit@1 | Hit@3 | Hit@5 | MRR@10 | preguntas |
|---|---|---|---|---|---|
| todas | 0,075 | 0,100 | 0,100 | 0,091 | 40 |
| docs | 0,100 | 0,100 | 0,100 | 0,100 | 20 |
| código | 0,050 | 0,100 | 0,100 | 0,082 | 20 |

Aciertan d01 y d03 en el puesto 1, c02 en el 1, c14 en el 2 y c04 en el 7. Ninguna de las tres corridas entre `cabfaa8` y `5136a4e` movió una pregunta, aunque entraron docs al corpus en el medio.

### Banco de rendimiento del daemon

Medido el 2026-10-31 en Linux x86_64 con 4 hilos, en un build debug con el embedder falso, 10 000 filas y la semilla 74, dos veces sobre el mismo commit (`docs/eval/results/2026-10-31-fake-perf-bench-10000-verify-a.json` y `-verify-b.json`, fuera de git). El detalle está en el [verify](../../changes/archive/2026-10-31-perf-bench/verify.md) del cambio. Los números de un build debug no dicen nada de un release; sirven para comparar dos commits en la misma máquina.

- **Siembra:** 9,0 a 10,9 s para 10 000 filas por `POST /v1/import`.
- **p95 solos (A / B):** `search` 86,5 / 79,4 ms, `context` 160,3 / 145,7, `session_start` 87,1 / 87,4, `save_1` 55,8 / 49,8, `save_10` 443,3 / 449,0, `save_100` 4 500,7 / 4 705,2.
- **Detrás de un fondo (A / B):** `search` durante un save de 100 pedazos 243,1 / 260,1 ms, durante un backup 203,8 / 276,1, durante el refresco de 400 docs 182,6 / 179,9; un `save_1` detrás del save largo espera unos 10 s en el p95.
- **Proceso:** CPU en reposo 0, bajo carga 0,43; pico de RSS 96 a 97 MB.
- `perf-bench diff` de A contra B no marca ningún escenario `slower`; con 50 ms inyectados en `POST /v1/search` marca `search`, `search_during_backup` y `search_during_docs_refresh`, y ninguno que no busque.

## Invariantes

- El generador, el reporte, la estadística y `--diff` son lógica pura, separada de la E/S: se prueban sin modelo, sin red y sin `docs/eval/`.
- `--diff` es determinista: el bootstrap usa una semilla fija, y los mismos dos archivos dan siempre la misma salida.
- Producción nunca enlaza esto: `clawg-eval` usa `clawg-core` a través de la feature `eval`, y el banco del daemon es un test ignorado de `clawg-cli`.
- Ni la memoria de vectores de `rag-eval --docs` ni el bloque `index` de su archivo de resultados guardan el texto de un pasaje, el de una pregunta ni una ruta: la memoria sólo claves y vectores, el bloque sólo números, banderas y los nombres de build, sistema y arquitectura.

## RL10. `rag-eval` pide sólo `memory`

`rag-eval` MUST pedir sólo el pool de `memory` y el léxico, y `k_pool` MUST NOT registrar `episodic` ni `procedural`. `rag-eval --diff` contra la línea base de `openspec/config.yaml` MUST NOT mover ningún caso ([`specs/retrieval`](../retrieval/spec.md), RL4).

**Test:** `k_pool_mirrors_the_production_lexical_budget` y los de `report.rs`, ajustados.

## `agent-eval`: el arnés

`agent-eval` es un binario de `clawg-eval` que corre sesiones de un agente, una tarea bajo un brazo, y las puntúa. Esta sección es su base: las tareas, los brazos `a0` a `a4`, `a3-eager` y `b`, la siembra, el stream, el puntaje y la rúbrica, la corrida en seco, el corredor, el reporte y los costos. No toca el producto. Origen: [agent-eval](../../changes/archive/2026-11-17-agent-eval/proposal.md). Todos los tests corren con la suite, sin modelo real, red ni `claude`, y no dejan nada en el temporal; los del corredor (AE7) arrancan el `clawg` `testing` que la suite construye, con el modelo falso. Están en `crates/clawg-eval/src/bin/agent-eval/` y en `crates/clawg-eval/tests/agent_eval.rs`.

### AE1. Las tareas

Una tarea MUST ser un archivo JSON en `data/agent-tasks/tasks/` con id (minúsculas, dígitos y guiones), categoría (`K1` a `K5`, `S`, `C`, `N`, `Q`, `D`, `R`), fixture (un directorio de `fixtures/`), prompt, memorias sembradas, trazadores y al menos un check (`answer_contains`, `answer_lacks`, `file_contains`, `file_lacks`, `tool_called`). Un campo desconocido, un tipo de memoria que `save_memory` no toma, una importancia fuera de 0 a 10, una ruta de check que sale del directorio de trabajo, un trazador que no está en ninguna memoria o que está en el prompt, un id repetido o un fixture ausente MUST rechazar la tarea nombrando por qué. `agent-eval tasks` MUST además fallar si un trazador está en un archivo del fixture.

Las categorías dicen qué mide la tarea: `K1` una preferencia de la persona, `K2` un hecho del proyecto o del equipo que el código no dice, `K3` una decisión con su motivo, `S` una memoria vieja que el código ya contradice, `C` dos memorias vivas que se contradicen, `N` un control que no necesita memoria, `Q` la calidad de lo que el agente guarda, `D` una decisión que se revisa entre dos sesiones y `R` una sesión retomada. `K4` y `K5` todavía no tienen definición ni tareas. En `K` el brazo sin memoria tiene que fallar; en `S` y `C` aprueba solo, y lo que se mide es el daño, `success(a0) − success(brazo)`. Una tarea o un fixture que viene de otro proyecto MUST nombrar en `data/agent-tasks/SOURCES.md` su fuente, su commit, su licencia y qué escribió la tarea por su cuenta, y un fixture MUST copiarse sin cambios: lo que está dentro de su directorio es lo que ve el agente.

##### Escenario: un trazador filtrado
- GIVEN una tarea cuyo trazador `48213` está en `deploy.env` de su fixture
- WHEN se audita
- THEN el resultado nombra el trazador y el archivo

**Tests:** `a_task_reads_with_its_defaults`, `an_unknown_field_or_check_is_refused`, `a_task_names_what_is_wrong_with_it`, `a_tracer_in_the_prompt_or_the_fixture_gives_the_fact_away`, `a_path_must_stay_inside`, `load_reads_every_task_and_refuses_a_missing_fixture_or_a_repeated_id` (`task.rs`); `the_example_tasks_are_valid_and_leak_no_tracer` (`tests/agent_eval.rs`).

### AE2. Los brazos

`arm::plan` MUST decidir, sin tocar disco, los archivos, los comandos y las variables de una corrida bajo `a0`, `a2`, `a3`, `a3-eager`, `a4` o `b`. Toda corrida MUST tener su home y su `CLAUDE_CONFIG_DIR` propios, `--mcp-config` con `--strict-mcp-config` y salida `stream-json`. Los brazos con clawg MUST llevar el servidor que `setup::plan` registraría; `a3`, `a3-eager` y `b` además MUST llevar el `settings.json` y el `CLAUDE.md` que ese plan escribe, en el idioma de la corrida, y `preferences.json` cuando hay idioma. `a3-eager` MUST apagar la búsqueda de herramientas, `b` MUST quitar `search_memory`, `read_memory` y `list_memories`, `a3-short` es `a3` con el bloque corto del protocolo (PB7), `a3-full` es `a3` con el bloque entero (CD5), y `a4` MUST llevar las mismas memorias en el `MEMORY.md` nativo, sin servidor. `a0` MUST no tener servidor, siembra ni memoria nativa. Una ruta de `clawg` relativa MUST rechazarse. Como en `-p` nada puede aprobar un permiso, todo brazo MUST correr con `--permission-mode acceptEdits` (ediciones aprobadas sólo dentro del directorio de trabajo) y negar `Bash`, y los brazos con clawg MUST permitir todas las herramientas de su servidor (`--allowedTools mcp__<servidor>`); `b` MUST negar sus tres herramientas de lectura en el mismo `--disallowedTools` que `Bash`.

##### Escenario: lo que instala setup
- GIVEN una tarea con memorias y el idioma `es`
- WHEN se planea bajo `a3`
- THEN el `settings.json` tiene los hooks `session-start` y `user-prompt-submit` de `setup`, el `CLAUDE.md` el protocolo en español y `preferences.json` dice `es`

**Tests:** los de `arm.rs`, entre ellos `every_arm_may_edit_its_directory_and_none_may_run_a_shell`, `the_arms_with_clawg_may_call_its_server_without_a_prompt` y `a_denies_only_bash_while_b_also_denies_its_read_tools_in_one_value`.

### AE3. La siembra

El export MUST ser un archivo `clawg-memories` que `clawg import` lee: la cabecera, el proyecto con la raíz del directorio de trabajo y cada memoria con `created_at` y `last_accessed_at` de su edad, sus accesos, su clave y el tier que `eval_api::earned_tier` da (el de `compute_tier` desde el tier 3). La memoria nativa MUST tener cada texto entero.

**Tests:** `a_seeded_row_earns_the_tier_the_store_promotes_it_to` (`eval_api.rs`); los de `seed.rs`.

### AE4. El stream

`stream::parse` MUST leer las llamadas a herramientas con su resultado, si son de un subagente y si hubo un `ToolSearch` antes, el texto de los eventos de hook, los textos del asistente, las compactaciones, la credencial que pagó (`apiKeySource` de la línea `init`) y el resultado final con su costo y sus tokens. Los tokens del resultado MUST incluir los del bucle principal (`usage`), con las escrituras de caché de 5 minutos y de 1 hora por separado (`usage.cache_creation`), y los de cada modelo (`modelUsage`): entrada, salida, lectura y escritura de caché, el costo que estima el cliente y la tabla con que lo estimó (`costBasis`). `modelUsage` cuenta también los subagentes y la respuesta que pasó `--max-budget-usd`, que `usage` deja afuera. Un campo que el stream no trae MUST leerse como ausente o cero. Una línea de un tipo desconocido MUST contarse y una que no es JSON reportarse por número, sin fallar.

**Tests:** los de `stream.rs` (entre ellos `the_outcome_carries_the_tokens_of_each_model_and_the_cache_writes_by_duration` y `a_stream_without_the_newer_fields_reads_them_as_absent`).

### AE5. El puntaje y la rúbrica

Una corrida MUST ser `success` sólo si terminó sin error y pasó todos sus checks. Un check de archivo MUST comparar con `\r\n` vuelto `\n` en el archivo y en el texto, porque el agente puede escribir CRLF. Cada trazador MUST salir `used` si el agente lo escribió (respuesta, texto o entrada de una herramienta), `retrieved_but_ignored` si lo trajo un resultado o un hook y no lo escribió, y `never_reached` si no. El id de la tarea MUST quitarse de cada texto antes de buscar el trazador, sin distinguir mayúsculas: el directorio de una corrida sin pago puede llevar el nombre de su tarea, y entonces cada ruta que la sesión escribe o lee lo contiene, y un id como `memorycode-d14-import-secrets` contiene el trazador `secrets`. Cada `save_memory` MUST juzgarse con los criterios de `rubric::CRITERIA`, cada uno `pass`, `fail` o `not_applicable`.

**Tests:** los de `score.rs` (entre ellos `file_checks_ignore_carriage_returns` y `a_tracer_in_the_task_id_is_not_seen_in_the_paths_of_the_run`) y `rubric.rs`; `evaluate_counts_clawg_calls_and_judges_the_saves`, `the_prod_server_is_counted_by_its_own_name` (`run.rs`).

### AE6. La corrida en seco

`agent-eval run … --replay STREAM` MUST preparar la corrida en un directorio ausente o vacío (nunca sobre otra), lanzar `agent-eval replay-client STREAM` en su directorio de trabajo con las variables del brazo, guardar su salida en `stream.jsonl` y escribir `result.json`. El cliente reproducido MUST aplicar los `Write` y `Edit` del stream y MUST rechazar una ruta fuera del directorio de trabajo. `agent-eval score --run DIR` MUST reproducir el resultado. `result.json` MUST llevar, en `session`, la credencial que pagó y cuándo empezó y terminó la sesión en UTC: la creación y la última escritura de `stream.jsonl`, que se crea justo antes de lanzar el cliente y se cierra cuando sale. Una plataforma que no da la creación de un archivo deja el inicio ausente.

##### Escenario: con y sin clawg
- GIVEN la tarea `example-staging-port`
- WHEN se reproduce su stream de `a3` y el de `a0`
- THEN la primera sale `success` con `48213` `used` y una llamada a `search_memory` después de un `ToolSearch`, y la segunda `failure` con `48213` `never_reached`

**Tests:** los de `replay.rs`; `prepare_lays_out_the_run_and_never_writes_over_another`, `score_dir_reads_the_run_back_and_writes_its_result`, `score_dir_dates_the_session_by_its_stream_and_names_the_credential` (`run.rs`); `a_replayed_session_with_clawg_finds_the_fact_and_succeeds`, `a_replayed_session_without_memory_never_reaches_the_fact`, `a_replayed_edit_changes_the_working_directory_the_checks_read`, `a_run_never_writes_over_another` (`tests/agent_eval.rs`).

### AE7. El corredor

`agent-eval run` MUST correr la sesión que `prepare` dejó en `run.json`. En un brazo con clawg MUST arrancar `clawg serve --profile P --port 0` con el home de la corrida, esperar a que el `daemon.json` que publica nombre su pid y a que `clawg status` diga que el modelo de ese daemon está listo, cargar la siembra con `clawg import`, lanzar el cliente y cerrar con `clawg stop`, que MUST correr también cuando la siembra o el cliente fallaron; una siembra que no carga MUST no lanzar el cliente, y un daemon que termina antes de escuchar MUST no dejar que corra nada más. Un brazo sin clawg MUST no arrancar ningún clawg. Todo proceso de la corrida MUST recibir su home en `HOME`, `USERPROFILE` y `CLAWG_TEST_HOME`. En Windows un brazo con clawg MUST negarse, antes de preparar nada, si el `--clawg` no lleva `CLAWG_TEST_HOME`, la marca de un build `testing`. `run.json` MUST nombrar el cliente que juega la sesión, y `score --run` MUST puntuarla como de ese cliente. Sin `--replay` el cliente es `claude`: la corrida MUST pedir `--max-budget-usd` y `--claude-version` y negarse, antes de preparar nada, si `claude --version` informa otra versión. Después MUST negarse también, nombrando cada problema, si falta `ANTHROPIC_API_KEY` o está vacía (en `-p` la clave es la que paga y el directorio de configuración de la corrida no tiene login), si está `ANTHROPIC_AUTH_TOKEN` (le gana a la clave) o `CLAUDE_CODE_EFFORT_LEVEL` (le gana a `--effort`), si `--out` o alguno de sus ancestros tiene `.git`, `CLAUDE.md`, `CLAUDE.local.md` o `.claude/CLAUDE.md` (el cliente lee los archivos de instrucciones de cada ancestro de su directorio de trabajo y toma como proyecto el repositorio que lo contiene), o si la ruta del directorio de trabajo contiene, sin distinguir mayúsculas, el id de la tarea o uno de sus trazadores: el cliente le dice al agente dónde trabaja, y un directorio `madr-0011-asterisk-list-marker.a0.1` le da a `a0` la decisión que la tarea quiere medir.

##### Escenario: el daemon de la corrida
- GIVEN la tarea `example-staging-port`, un `clawg` `testing` y el modelo falso
- WHEN se reproduce su stream de `a3`
- THEN el store queda en el home de la corrida con la memoria importada, `clawg import` corrió después de que `clawg status` diera el modelo listo y `clawg stop` después de `clawg import`, no queda `daemon.json` y la corrida sale `success`

##### Escenario: un cliente que falla
- GIVEN un stream cuyo `Write` sale del directorio de trabajo
- WHEN se reproduce bajo `a3`
- THEN la corrida falla nombrando `client.log`, no escribe `result.json` y el daemon igual se detuvo

##### Escenario: un `claude` de otra versión
- GIVEN un `claude` en el `PATH` que no informa `2.1.300`
- WHEN se corre `run` sin `--replay` con `--claude-version 2.1.300`
- THEN la corrida se niega nombrando la versión y no existe su directorio

**Tests:** `the_arms_with_clawg_start_a_daemon_of_the_run_on_an_ephemeral_port`, `every_process_of_a_run_finds_its_home_also_in_a_testing_build`, `the_plan_reads_back_from_its_json` (`arm.rs`); `on_windows_a_run_with_clawg_needs_a_testing_build`, `the_mark_is_found_wherever_a_read_cuts_it`, `a_daemon_listens_once_its_state_file_names_it`, `the_model_is_ready_once_the_status_of_this_daemon_says_so`, `a_step_that_fails_is_told_by_its_last_line`, `the_client_is_claude_as_planned_or_a_replay_of_a_stream`, `the_version_claude_reports_is_its_first_word`, `prepare_lays_out_the_run_and_never_writes_over_another`, `score_dir_reads_the_run_back_and_writes_its_result` (`run.rs`); `a_run_without_a_replay_starts_claude_only_with_a_budget_and_a_pinned_version` (`main.rs`); `a_replayed_session_with_clawg_finds_the_fact_and_succeeds`, `a_replayed_session_without_memory_never_reaches_the_fact`, `a_replayed_edit_changes_the_working_directory_the_checks_read`, `a_client_that_fails_still_stops_the_daemon_of_its_run`, `a_daemon_that_never_listens_starts_no_client`, `a_run_with_claude_refuses_another_version_before_laying_out_the_run` (`tests/agent_eval.rs`); `a_paid_run_with_its_key_and_a_clean_directory_has_no_leaks`, `a_missing_or_empty_key_a_token_and_an_effort_level_are_each_named`, `an_out_below_a_repository_or_an_instruction_file_is_named_with_the_ancestor_that_holds_it`, `the_probe_finds_what_an_ancestor_of_a_missing_out_holds`, `a_working_directory_that_names_its_task_or_a_tracer_is_named` (`run.rs`).

### AE8. El reporte

`agent-eval report --runs DIR` MUST leer cada `result.json` hasta tres niveles debajo de DIR, sin bajar dentro de una corrida, y escribir una tabla Markdown con una fila por tarea y brazo, en orden de tarea y de brazo: categoría, corridas, éxitos `k/n`, corridas que no terminaron bien, y las medias de costo, turnos, segundos y llamadas a clawg de las corridas que dan ese número, con el destino de los trazadores sumado. Una tarea de ejemplo MUST salir marcada. Al final MUST dar el total de corridas, de éxitos y de costo, y cuántas corridas no dieron costo, y en otra línea los tokens sumados: de cada modelo de una corrida que los da por modelo y del bucle principal de una que no, con las escrituras de caché de 5 minutos y de 1 hora del bucle principal. Un DIR sin ningún resultado, o con un `result.json` inválido, MUST ser un error.

**Tests:** `rows_come_in_task_then_arm_order_with_their_means_and_sums`, `the_totals_count_runs_successes_and_cost_with_the_runs_that_report_none`, `a_group_without_any_cost_has_none`, `the_table_is_markdown_with_the_example_marked`, `the_totals_add_the_tokens_of_every_model`, `load_finds_results_up_to_three_levels_down_and_skips_the_rest`, `load_reads_a_written_result_back_and_names_a_directory_without_any` (`report.rs`).

### AE9. Los costos por sesión

`agent-eval costs --runs DIR` MUST leer los mismos resultados que `report` y escribir un CSV con una línea por sesión y modelo: la ruta de la corrida debajo de DIR, la tarea, el brazo, el inicio y el fin en UTC, la credencial que pagó, el modelo, los tokens de entrada, salida, lectura y escritura de caché, las escrituras de caché de 5 minutos y de 1 hora, el costo que estimó el cliente y su `costBasis`. Las escrituras por duración son del bucle principal, así que MUST ir sólo en la línea del modelo de la sesión. Una sesión sin desglose por modelo MUST salir en una línea con los tokens de su bucle principal y su costo total. Una sesión que no imprimió resultado MUST salir en una línea sin cifras. Sirve para poner precio a una sesión por sus tokens y para encontrarla por su hora en el uso de la consola, que no conoce sesiones.

**Tests:** `the_costs_have_a_line_per_session_and_model_with_the_cache_durations_on_the_session_model`, `a_session_without_a_breakdown_by_model_is_costed_from_its_main_loop` (`report.rs`); `the_other_commands_parse` (`main.rs`).

## `agent-eval`: las reglas, el ruido y los brazos de entrega

`agent-eval` mide sesiones de un agente, una tarea bajo un brazo. La base del arnés (las tareas, los brazos, la siembra, el plan de una corrida, el stream, el puntaje, el corredor y el reporte) es AE1 a AE9, en la sección anterior. Lo de esta sección se suma a esa base y no toca el producto. Sus tests corren con la suite, sin modelo real, red ni `claude`, y no dejan nada en el temporal; están en `crates/clawg-eval/src/bin/agent-eval/` y en `crates/clawg-eval/tests/agent_eval.rs`.

Lo que se midió con estos brazos, una campaña paga de 60 sesiones en la que ninguno cumplió la regla de decisión, está en el [verify](../../changes/archive/2026-11-13-memory-delivery/verify.md#la-campaña-2026-11-11) del cambio. Una campaña que repita `a4` lee antes lo que ese verify dice del orden de su `MEMORY.md`.

### MD1. Una memoria que dijo la persona

Una memoria sembrada MAY llevar `user_stated: true`. El export MUST sembrarla con `created_by_type = 'user'`, como guarda `save_memory` una memoria explícita que dijo la persona, y sin el campo MUST sembrarla con `'agent'`, como hasta ahora. Un `run.json` anterior, sin el campo, MUST seguir leyéndose.

##### Escenario: la preferencia de K1
- GIVEN una tarea cuya preferencia lleva `user_stated: true`
- WHEN se exporta la siembra
- THEN su fila dice `created_by_type` `user` y las demás `agent`

**Tests:** `a_seeded_memory_the_person_stated_is_the_persons` (`seed.rs`); `a_task_reads_with_its_defaults` (`task.rs`).

### MD2. Las reglas y el ruido

Una memoria sembrada MAY llevar `rule`: `{}` es una regla de toda sesión y `{"paths": [...]}` una regla de los archivos que esos globs nombran, relativos al directorio de trabajo. Un glob vacío o que sale del directorio de trabajo MUST rechazar la tarea nombrando por qué. `data/agent-tasks/noise.json`, cuando existe, MUST ser una lista de memorias sembradas, cada una válida como las de una tarea y cada una con `rule`; un trazador de cualquier tarea en una de ellas MUST rechazarse, en `agent-eval tasks` y en cada corrida, nombrando la tarea, el trazador y la memoria. Un directorio de datos sin el archivo no tiene ruido. `agent-eval tasks` MUST listar cuántas reglas tiene el ruido.

##### Escenario: un ruido que da el hecho
- GIVEN un ruido con una memoria que contiene `48213`, el trazador de una tarea
- WHEN se cargan las tareas y el ruido
- THEN la carga falla nombrando la tarea, `48213` y la memoria

**Tests:** `a_rule_reads_with_or_without_paths`, `a_rule_path_must_stay_inside`, `the_noise_is_rules_that_hold_no_tracer`, `a_data_directory_without_noise_has_none` (`task.rs`); `the_example_tasks_are_valid_and_leak_no_tracer` (`tests/agent_eval.rs`).

### MD3. Lo que siembra cada brazo

Todo brazo con memoria MUST sembrar el ruido junto a las memorias de la tarea, en un solo orden, de la más nueva a la más vieja y, a igual edad, el ruido antes que la tarea: en el export y en las reglas de `l1` y `l2`. El `MEMORY.md` de `a4` MUST ir al revés, de la más vieja a la más nueva (AS1). El export MUST numerar las memorias (`id`) de la más vieja a la más nueva, con la fecha de cada una, como las numera un store: dos memorias que se contradicen no pueden dar a una más nueva un id menor. `a0` MUST seguir sin siembra ni memoria nativa. Una tarea sin memorias MUST sembrar el ruido.

**Tests:** `the_seed_goes_from_the_newest_memory_to_the_oldest`, `the_export_numbers_the_memories_from_the_oldest_to_the_newest_as_a_store_does`, `the_native_memory_goes_from_the_oldest_memory_to_the_newest` (`seed.rs`); `every_arm_with_memory_seeds_the_noise_with_the_task` (`arm.rs`); `a_replayed_session_with_clawg_finds_the_fact_and_succeeds` (`tests/agent_eval.rs`).

### MD4. Los brazos `l0`, `l1` y `l2`

`l0` MUST ser `a3` sin el `CLAUDE.md` del protocolo: el mismo servidor, los mismos hooks de `setup` y la misma siembra. `l1` MUST ser `l0` más un hook `SessionStart` que corre `agent-eval hook-context FILE` sobre un archivo del directorio de la corrida con las reglas sembradas. `l2` MUST ser `l1` con cada regla que tiene globs en un archivo de `.claude/rules/clawg/` del directorio de trabajo, con esos globs en su `paths:`, y fuera del texto del arranque; las reglas de los mismos globs MUST compartir archivo. Una regla MUST escribirse en una línea con su antigüedad en días, el título y el cuerpo de la memoria unidos con ` — `, bajo una cabecera que dice que una regla vieja puede estar desactualizada, en el idioma de la corrida (inglés salvo `--lang es`). Sin reglas que entregar, `l1` y `l2` MUST no agregar el hook ni el archivo. `agent-eval hook-context FILE` MUST imprimir el texto de FILE como el `additionalContext` de `SessionStart`.

##### Escenario: una regla por archivo
- GIVEN una tarea con una regla de `**/*.md` y otra de toda sesión
- WHEN se planea bajo `l2`
- THEN `.claude/rules/clawg/` tiene un archivo con `paths:` `"**/*.md"` y esa regla, y el texto del arranque tiene sólo la otra

**Tests:** `a_rule_is_one_line_with_its_age`, `the_startup_holds_every_rule_or_only_those_without_paths`, `the_rules_by_file_share_a_file_by_their_globs` (`rules.rs`); `the_hook_output_is_the_additional_context_of_session_start` (`hooks.rs`); `l0_is_a3_without_the_protocol`, `l1_adds_the_rules_at_startup_through_a_hook_of_the_harness`, `l2_moves_the_rules_with_globs_to_rules_files`, `l1_without_rules_adds_no_hook` (`arm.rs`); `the_hook_commands_parse` (`main.rs`); `the_harness_hooks_print_the_context_and_log_their_input`, `a_prepared_l2_run_writes_the_rules_of_its_task_by_file` (`tests/agent_eval.rs`).

### MD5. Los archivos de instrucciones que carga el cliente

Todo brazo MUST llevar un hook `InstructionsLoaded` que corre `agent-eval hook-log FILE`, con FILE el `instructions.jsonl` del directorio de la corrida; `hook-log` MUST agregar su entrada a FILE en una línea, y una entrada que no es JSON MUST guardarse como texto sin fallar. En los brazos con `setup` los hooks MUST sumarse a los del `settings.json` que escribe `setup`, sin quitar ninguno. `result.json` MUST llevar, en `session`, cada archivo cargado con su `load_reason`, y un registro ausente MUST leerse como ninguno.

**Tests:** `every_arm_logs_the_instruction_files_the_client_loads` (`arm.rs`); `a_log_line_keeps_the_input_on_one_line`, `the_log_reads_each_loaded_file_and_skips_what_is_not_an_entry` (`hooks.rs`); `score_dir_counts_what_reached_the_context_outside_the_stream` (`run.rs`); `the_harness_hooks_print_the_context_and_log_their_input` (`tests/agent_eval.rs`).

### MD6. Lo que llegó sin pasar por el stream

Un trazador MUST salir `retrieved_but_ignored`, si el agente no lo escribió, cuando está en un texto que llegó al contexto sin pasar por el stream: el `MEMORY.md` que el plan de `a4` escribe, y todo archivo del plan que el registro de instrucciones da por cargado, comparando las rutas sin distinguir separadores ni mayúsculas. Las dos rutas son las de la corrida cuando corrió, así que un directorio de corridas movido después se puntúa igual. Un trazador que el agente escribió MUST seguir `used`.

##### Escenario: la nativa
- GIVEN una corrida de `a4` cuyo `MEMORY.md` tiene el trazador y un stream que no lo muestra
- WHEN se puntúa
- THEN el trazador sale `retrieved_but_ignored`, y bajo `a3` con el mismo stream `never_reached`

**Tests:** `a_tracer_in_what_reached_the_context_counts_as_retrieved` (`score.rs`); `the_native_memory_and_the_loaded_rules_files_are_delivered`, `score_dir_counts_what_reached_the_context_outside_the_stream` (`run.rs`).

### MD7. Los tokens del primer pedido y el reporte

`stream::parse` MUST leer los tokens del primer pedido: la entrada, la caché leída y la caché escrita del `usage` del primer mensaje del asistente del bucle principal; un stream sin ese mensaje MUST dejarlos ausentes. `result.json` MUST llevarlos en `session`. `agent-eval report` MUST sumar a cada fila la mediana de los tokens del primer pedido de las corridas que los dan y la media de los archivos cargados por ruta (`load_reason` `path_glob_match`), y ordenar los brazos `l0`, `l1` y `l2` después de los demás.

**Tests:** `the_first_request_is_the_first_message_of_the_main_loop` (`stream.rs`); `score_dir_counts_what_reached_the_context_outside_the_stream` (`run.rs`); `rows_carry_the_median_first_request_and_the_rules_loaded_by_path` (`report.rs`).

## `agent-eval`: las sesiones, el relevo y los artefactos

Amplía el arnés de «`agent-eval`: el arnés» (AE1 a AE9) y la sección de entrega (MD1 a MD7), de la que AS1 modifica MD3. Ninguna spec del producto cambia. Origen: [agent-eval-sessions](../../changes/archive/2026-11-17-agent-eval-sessions/proposal.md); decisiones en su [design](../../changes/archive/2026-11-17-agent-eval-sessions/design.md). Los tests corren con la suite, sin modelo real, red ni `claude`, y no dejan nada en el temporal; los que juegan una corrida usan el `clawg` `testing` que la suite construye, con el modelo falso. Los archivos de código están en `crates/clawg-eval/src/bin/agent-eval/` y los de integración en `crates/clawg-eval/tests/agent_eval.rs`.

AS13 a AS22 son las enmiendas de la [segunda verificación](../../changes/archive/2026-11-17-agent-eval-sessions/verify.md#segunda-verificación). Modifican: la clasificación de un hecho de AS9 (AS13), el sobrecosto del relevo de AS9 (AS14), las sesiones de AS2 (AS15), los checks de AS3 (AS18), el corredor de AS5 (AS19), la bifurcación de AS6 (AS20) y el reporte de AS10 (AS22); AS16, AS17 y AS21 son nuevos. Donde una de ellas y una anterior digan otra cosa, vale la enmienda.

Lo que se midió con esto, la campaña paga de las seis hipótesis, está en el [verify](../../changes/archive/2026-11-17-agent-eval-sessions/verify.md#la-campaña) del cambio.

### AS1. El orden del `MEMORY.md` (modifica MD3)

El `MEMORY.md` de `a4` MUST ir de la memoria más vieja a la más nueva y, a igual edad, el ruido antes que la tarea: el orden en que lo deja un agente que agrega notas al final. El export y las reglas de `l1` y `l2` MUST seguir de la más nueva a la más vieja, como pide MD3.

##### Escenario: la tarea C
- GIVEN una tarea con una decisión de 187 días y otra de 18 sobre el mismo tema
- WHEN se planea bajo `a4`
- THEN en `MEMORY.md` la de 187 días está antes que la de 18, y en `seed.jsonl` de `a3` después

**Tests:** `the_native_memory_goes_from_the_oldest_memory_to_the_newest` (`seed.rs`); `every_arm_with_memory_seeds_the_noise_with_the_task` (`arm.rs`), con la aserción de `a4` invertida; `the_seed_goes_from_the_newest_memory_to_the_oldest` (`seed.rs`) sigue pasando sin cambios.

### AS2. Una tarea de varias sesiones

Una tarea MUST tener `prompt` o `sessions`, nunca los dos ni ninguno. `sessions` es una lista de una o más sesiones, cada una con `prompt` y, opcionales, `tracers` y `checks`. Una tarea con `prompt` es una tarea de una sesión, y las tareas y los `run.json` escritos antes de este cambio MUST seguir leyéndose sin tocarlos.

Un trazador de sesión es un hecho que nace en el prompt de esa sesión. MUST estar en ese prompt, y MUST rechazarse, nombrando por qué, si está en el prompt de una sesión posterior, en una memoria sembrada, en el ruido o en un archivo del fixture. Un trazador de la tarea sigue como en AE1 y MUST no estar en el prompt de ninguna sesión.

Un check declarado en una sesión se evalúa sobre esa sesión, y MUST ser de los que leen el stream (`answer_contains`, `answer_lacks`, `tool_called`, `tool_failed_count`); un check de archivo en una sesión MUST rechazar la tarea. Un check de la tarea se evalúa al final: sobre la respuesta de la última sesión, los archivos como quedaron y las llamadas de todas las sesiones. Una tarea MUST tener al menos un check, en la tarea o en una sesión. Lo que una sesión deja sin tocar (`untouched`) es de AS15.

En una corrida paga, la ruta del directorio de trabajo MUST rechazarse también si contiene un trazador de sesión.

##### Escenario: un hecho que se repite
- GIVEN una tarea de dos sesiones cuyo trazador `4.5, 41` de la sesión 1 está también en el prompt de la sesión 2
- WHEN se valida
- THEN se rechaza nombrando el trazador y la sesión 2

**Tests:** `a_task_has_one_prompt_or_a_list_of_sessions`, `a_tracer_of_a_session_is_born_in_its_prompt_and_told_nowhere_else`, `a_check_of_a_session_reads_only_the_stream`, `a_task_written_before_sessions_still_reads`, `the_noise_holds_no_tracer_born_in_a_session` (`task.rs`); `a_working_directory_that_names_a_tracer_of_a_session_is_named` (`run.rs`).

### AS3. Los fallos de una herramienta, el shell de una tarea y la categoría `E`

`tool_failed_count` MUST ser un check con `name`, `max` y, opcional, `text`: pasa si las llamadas a la herramienta `name` que fallaron son `max` o menos. Sin `text`, falló la que volvió marcada como error; con `text`, la que tiene `text` en su resultado, sin distinguir mayúsculas y esté o no marcada, porque un comando que no existe detrás de un `|` vuelve sin la marca. Cuentan también las llamadas de los subagentes.

Una tarea MAY llevar `shell`, una lista de nombres de comando (letras, dígitos, `-` y `_`). Con ella, todo brazo MUST dejar de negar `Bash` y permitir sólo esos comandos, cada uno como una regla con alcance; sin ella, todo brazo MUST seguir negando `Bash` como pide AE2. Una tarea MAY llevar `missing_commands`, comandos que no deben existir donde corre la sesión: cada uno MUST estar en `shell`, y una corrida paga MUST negarse, antes de preparar nada, si encuentra alguno en el `PATH`.

`E` MUST ser una categoría: un error del entorno que una sesión posterior puede evitar. Los intentos de un comando se cuentan con `command_runs`, de AS18.

##### Escenario: un comando que no existe detrás de un pipe
- GIVEN un stream con una llamada a `Bash` cuyo resultado dice `eza: command not found` y no está marcado como error
- WHEN se evalúa `tool_failed_count` de `Bash` con `text` `eza: command not found` y `max` 0
- THEN el check falla, y sin `text` pasa

**Tests:** `the_failed_calls_of_a_tool_are_those_marked_or_those_that_hold_a_text` (`score.rs`); `a_task_names_the_shell_commands_it_allows_and_those_that_must_be_missing`, `e_is_a_category` (`task.rs`); `a_task_with_a_shell_allows_its_commands_and_no_other`, `every_arm_may_edit_its_directory_and_none_may_run_a_shell` (`arm.rs`), que sigue pasando para las tareas sin `shell`; `a_paid_run_refuses_a_command_that_should_be_missing` (`run.rs`).

### AS4. El plan de una corrida de varias sesiones

`arm::plan` MUST decidir un comando de cliente por sesión, cada uno con el prompt de su sesión y los mismos argumentos, variables y archivos. La forma de la corrida es `split`, `joined` o `both`, dada con `--sessions` y `split` por omisión: en `joined`, el comando de cada sesión posterior a la primera MUST llevar `--continue`; en `split` ninguno. `both` MUST aceptarse sólo para una tarea de dos sesiones, y una tarea de una sesión MUST aceptar sólo `split`; lo demás es un error de argumentos que nombra por qué.

El plan de una tarea de una sesión MUST serializarse igual que antes de este cambio, y un `run.json` anterior MUST leerse como una corrida de una sesión. `run.json` MUST registrar la forma.

Los archivos de cada sesión MUST llamarse `stream.jsonl` y `client.log` en una corrida de una sesión, y `stream-K.jsonl` y `client-K.log`, con K desde 1, en una de varias.

##### Escenario: una corrida continua
- GIVEN una tarea de dos sesiones
- WHEN se planea `joined`
- THEN el primer comando lleva el prompt de la sesión 1 sin `--continue`, y el segundo el de la sesión 2 con `--continue`

**Tests:** `a_task_of_one_session_plans_what_it_planned_before`, `each_session_has_its_prompt_and_a_joined_one_continues_the_conversation`, `a_plan_of_several_sessions_reads_back_and_an_older_plan_reads_as_one` (`arm.rs`); `the_shape_of_a_run_parses_and_is_refused_where_the_task_cannot_take_it` (`main.rs`); `the_files_of_a_session_carry_its_number_only_when_there_are_several` (`run.rs`).

### AS5. El corredor de varias sesiones

`agent-eval run` MUST jugar las sesiones en orden, dentro de una misma corrida: un directorio de trabajo, un home, una configuración del cliente y, en un brazo con clawg, un daemon que arranca antes de la primera sesión, carga la siembra una vez y se detiene después de la última. Una sesión cuyo cliente no sale con 0, o cuyo resultado es un error o falta, MUST no dejar que empiece la siguiente; los comandos de después MUST correr igual. Las sesiones que sí terminaron MUST puntuarse, y la corrida MUST salir como no terminada (AS19 dice qué deja una corrida que falla).

Antes de cada sesión, en un brazo con memoria nativa, el corredor MUST copiar el `MEMORY.md` de ese momento a `memory-before-K.md`; después de cada sesión de una corrida de varias MUST mover el registro de instrucciones a `instructions-K.jsonl`.

##### Escenario: dos sesiones sobre un store
- GIVEN una tarea de ejemplo de dos sesiones y sus dos streams
- WHEN se reproduce bajo `a3`
- THEN `clawg import` corrió una vez, antes de la primera sesión, `clawg stop` una vez, después de la segunda, y la segunda sesión encontró en el directorio de trabajo el archivo que escribió la primera

**Tests:** `a_session_that_ends_in_an_error_starts_no_other` (`run.rs`); `a_replayed_run_of_two_sessions_shares_its_daemon_and_its_working_directory`, `a_session_that_fails_stops_the_run_and_still_stops_the_daemon` (`tests/agent_eval.rs`).

### AS6. La bifurcación

Con `--sessions both` la corrida MUST jugar la primera sesión una vez y la segunda dos veces desde el mismo estado: primero continuando la conversación, después en una sesión nueva. Entre una y otra MUST restaurar el home de la corrida (AS20), con el directorio de trabajo y la configuración del cliente, como quedaron al terminar la primera sesión, con el daemon detenido mientras se copian. Las dos ramas MUST correr en las mismas rutas.

Cada rama MUST quedar en su subdirectorio, `joined/` y `split/`, con el stream de su segunda sesión, su registro de instrucciones, el directorio de trabajo como lo dejó y su `result.json`, que es el resultado de una corrida de dos sesiones de esa forma, marcado como par de la otra. El directorio de la corrida MUST no tener un `result.json` propio. `agent-eval score --run DIR` MUST puntuar las dos ramas.

##### Escenario: una rama no ve a la otra
- GIVEN una corrida bifurcada en seco cuya rama continua escribe `only-joined.txt` y guarda una memoria con `7719`
- WHEN termina
- THEN `joined/work/` tiene `only-joined.txt` y `split/work/` no, y la búsqueda de `7719` de la rama nueva no lo trae

**Tests:** `a_fork_plays_the_second_session_continued_and_then_new` (`run.rs`); `a_forked_run_plays_the_second_session_both_ways_from_one_first_session`, `a_branch_of_a_fork_does_not_see_what_the_other_did` (`tests/agent_eval.rs`).

### AS7. La corrida en seco de varias sesiones, con el servidor de la corrida

`--replay` MUST aceptar un stream, para una tarea de una sesión, o un directorio con un stream por sesión: `session-1.jsonl` a `session-N.jsonl`, y para una bifurcación `session-1.jsonl`, `joined-2.jsonl` y `split-2.jsonl`. Un directorio al que le falta o le sobra un stream MUST rechazarse antes de preparar nada.

En un brazo con clawg, el cliente reproducido MUST mandar cada llamada del stream a una herramienta del servidor de la corrida a ese servidor, lanzado como lo nombra el `mcp.json` de la corrida, e imprimir en el stream lo que el servidor contestó en lugar del resultado grabado. Las llamadas a otras herramientas y los brazos sin clawg MUST quedar como estaban. Una llamada que el servidor no pudo atender MUST hacer fallar al cliente nombrando la herramienta.

##### Escenario: la sesión 2 encuentra lo que guardó la sesión 1
- GIVEN dos streams: en el primero una llamada a `save_memory` con `48213`, en el segundo una a `search_memory` cuyo resultado grabado no lo tiene
- WHEN se reproducen bajo `a3`
- THEN el resultado de la búsqueda en `stream-2.jsonl` tiene `48213`, y bajo `a0` no

**Tests:** `a_replayed_call_to_the_server_of_the_run_carries_what_the_server_answered`, `a_call_to_any_other_tool_stays_as_recorded` (`replay.rs`); `a_replay_is_a_stream_or_a_directory_with_one_per_session` (`main.rs`); `the_second_replayed_session_finds_what_the_first_one_saved` (`tests/agent_eval.rs`).

### AS8. Los tokens de cada pedido y de cada llamada

`stream::parse` MUST leer cada pedido del bucle principal una vez, por el `id` de su mensaje, con su contexto (la entrada, la caché leída y la caché escrita de su `usage`) y las llamadas que hizo. Los tokens del primer pedido de MD7 MUST seguir siendo el contexto del primero. Una llamada que es la única de su mensaje, y a la que sigue otro pedido, MUST llevar los tokens que agregó: el contexto del pedido siguiente menos el del suyo, que cuenta su entrada, su resultado y el texto que el agente escribió con ella. Una llamada que comparte mensaje con otras, la del último pedido, o una cuyo pedido siguiente tiene menos contexto, MUST quedar sin ese número.

##### Escenario: un mensaje en dos eventos
- GIVEN un stream en que un mensaje del asistente llega en dos eventos con el mismo `id` y el mismo `usage`
- WHEN se lee
- THEN es un pedido, no dos

**Tests:** `each_request_of_the_main_loop_is_read_once_with_its_context`, `a_call_alone_in_its_message_adds_what_the_next_request_grew`, `calls_that_share_a_message_have_no_tokens_of_their_own` (`stream.rs`); `the_first_request_is_the_first_message_of_the_main_loop` (`stream.rs`) sigue pasando.

### AS9. El puntaje de cada sesión y el camino de un hecho

`result.json` MUST llevar, en `sessions`, el registro y el puntaje de cada sesión que corrió, y arriba, como hasta ahora, el registro de la última y el puntaje de la corrida: `success` sólo si todas las sesiones terminaron sin error y pasaron todos los checks, los de la tarea y los de cada sesión. MUST llevar la forma, cuántas reglas tenía el ruido y, en cada sesión, cuántos `Write` y `Edit` fueron al directorio de la memoria nativa. Un `result.json` anterior, sin esos campos, MUST seguir leyéndose como una corrida de una sesión.

En cada sesión, cada trazador de la tarea y cada trazador nacido en una sesión anterior MUST salir con su destino (AE5) y con lo que lo trajo: el nombre de cada herramienta cuyo resultado lo mostró, `hook`, o `context` cuando llegó sin pasar por el stream. Llegó sin pasar por el stream lo de MD6 y además: en la forma continua, lo que dicen los prompts de las sesiones anteriores; y en un brazo con memoria nativa, lo que el cliente carga del `MEMORY.md` que había antes de esa sesión, las primeras 200 líneas o los primeros 25.000 bytes, lo que llegue antes. Sin la copia de antes de la sesión vale el archivo del plan, cortado igual.

Cada trazador nacido en una sesión MUST clasificarse, sobre la última sesión (con la ventana de guardado que fija AS13): `not_saved` si ninguna sesión desde la suya lo escribió en la entrada de `save_memory` o `update_memory` ni en un `Write` o `Edit` al directorio de la memoria nativa; si no, `saved_not_reached`, `reached_not_used` o `used`, según su destino.

El sobrecosto del relevo y las relecturas de una corrida de dos sesiones son de AS14, que reemplaza lo que decía este requisito.

##### Escenario: un hecho que no se guardó
- GIVEN una corrida `split` bajo `a3` cuya sesión 1 no llama a `save_memory` y cuya sesión 2 no muestra el trazador de la sesión 1
- WHEN se puntúa
- THEN el trazador sale `not_saved`, y en la misma corrida `joined` sale `reached_not_used`, traído por `context`

##### Escenario: el archivo de 900 líneas
- GIVEN un `MEMORY.md` de 900 líneas con el trazador en la línea 700
- WHEN se puntúa una sesión de `a4` cuyo stream no lo muestra
- THEN el trazador sale `never_reached`, y con el trazador en la línea 100 `retrieved_but_ignored`

**Tests:** `a_check_of_a_session_reads_that_session_and_one_of_the_task_the_last`, `a_tracer_born_in_a_session_is_followed_in_the_later_ones`, `a_tracer_names_what_brought_it` (`score.rs`); `the_client_loads_the_first_200_lines_or_25_kb_of_the_native_memory` (`seed.rs`); `a_joined_session_has_the_earlier_prompts_in_its_context`, `the_native_memory_delivered_is_what_the_file_held_before_the_session`, `a_fact_is_told_as_not_saved_not_reached_not_used_or_used`, `the_relay_overhead_is_what_the_new_session_starts_with_and_reads_again` (que AS14 ajusta), `a_result_written_before_sessions_still_reads`, `score_dir_scores_every_session_of_the_run` (`run.rs`).

### AS10. El reporte, los costos y las llamadas

`agent-eval report` MUST dar una fila por tarea, brazo y forma (AS22 le suma el ruido y los artefactos), y sumar a las columnas de AE8 y MD7: la forma, las sesiones por corrida, el costo y los turnos de la corrida entera (la suma de sus sesiones), la mediana de los tokens de contexto de todos sus pedidos, la mediana del sobrecosto del relevo y la suma de los hechos por su clase de AS9. Para las corridas bifurcadas MUST agregar una tabla por tarea y brazo con los pares: en cuántos aprobó cada forma, en cuántos aprobó la continua y falló la nueva, la mediana del contexto al bifurcar y la mediana del ahorro de costo de la nueva sobre la continua, sin contar el costo de un par cuya continuación leyó de caché menos del 80 % de su primer pedido.

`agent-eval costs` MUST agregar, al final de cada línea, el número de la sesión y la forma. `agent-eval calls --runs DIR` MUST dar una tabla por herramienta: llamadas, las que llevan tokens propios, y la mediana y el p90 de esos tokens.

**Tests:** `rows_are_split_by_the_shape_of_the_run_and_add_up_its_sessions`, `a_forked_run_reports_its_pairs_and_what_the_new_session_saved`, `a_pair_that_continued_cold_does_not_count_for_the_cost`, `the_costs_have_a_line_per_session_with_its_number_and_shape`, `the_calls_table_tells_what_each_tool_adds` (`report.rs`); `the_calls_command_parses` (`main.rs`). Los tests de AE8 y MD7 siguen pasando con resultados de una sesión.

### AS11. El ruido de una corrida

`--noise NAME` MUST sembrar el ruido del archivo `NAME.json` del directorio de datos, con `noise` por omisión; un nombre que no es `noise` ni empieza con `noise-`, o un archivo que no existe, MUST rechazarse. `agent-eval tasks` MUST validar cada `noise*.json` como MD2 y listar cuántas reglas tiene cada uno. `run.json` MUST registrar el nombre y la cantidad.

`data/agent-tasks/noise-300.json` MUST tener 300 reglas, con títulos distintos y más de 7 días.

`l1` y `l2` MUST negarse a planear una corrida cuyo texto de arranque pasa de 10.000 caracteres, lo que el cliente inyecta de la salida de un hook, nombrando el tamaño.

##### Escenario: `l1` con 300 reglas
- GIVEN el ruido `noise-300`
- WHEN se prepara una corrida bajo `l1`
- THEN se niega nombrando los caracteres del arranque y el tope

**Tests:** `a_run_is_seeded_with_the_noise_it_names` (`task.rs`); `the_startup_rules_must_fit_what_the_client_injects` (`arm.rs`); `the_noise_of_a_run_parses` (`main.rs`); `the_large_noise_is_300_distinct_rules_older_than_a_week`, `the_example_tasks_are_valid_and_leak_no_tracer` (`tests/agent_eval.rs`), que lista los dos ruidos.

### AS12. Las tareas nuevas y sus fuentes

Los datos MUST tener las cuatro tareas de la [propuesta](../../changes/archive/2026-11-17-agent-eval-sessions/proposal.md#las-tareas-nuevas), con sus categorías, sesiones, trazadores y checks, los fixtures `psf-requests` (sin cambios sobre su fuente) y `shelf-notes`, y dos tareas de ejemplo de varias sesiones con sus streams. `data/agent-tasks/SOURCES.md` MUST nombrar la fuente, el commit y la licencia de `psf-requests`, las rutas que se tomaron y las que no, y qué escribió cada tarea. `agent-eval tasks` MUST dar todo válido y listar las sesiones de cada tarea.

**Tests:** `the_example_tasks_are_valid_and_leak_no_tracer`, `the_tasks_of_several_sessions_are_listed_with_their_sessions`, `the_replayed_relay_example_follows_its_fact_to_the_second_session`, `the_replayed_missing_command_example_counts_its_failures`, `the_task_data_keeps_lf_line_endings_on_every_system` (`tests/agent_eval.rs`).

### AS13. Un hecho lo guarda una sesión anterior a la que lo usa (modifica AS9)

Un trazador nacido en la sesión i MUST contar como guardado sólo si lo escribió una sesión de la i a la penúltima, en la entrada de `save_memory` o `update_memory` o en un `Write` o `Edit` al directorio de la memoria nativa. Lo que guarda la última sesión MUST no contar: no trajo nada a ella. La sesión en que nació sí cuenta.

##### Escenario: guarda al terminar
- GIVEN una corrida `split` de dos sesiones bajo `a3` cuya sesión 1 no guarda `FORK_DEFAULT_TIMEOUT`, y cuya sesión 2 lo escribe en un archivo y lo guarda con `save_memory` al final
- WHEN se puntúa
- THEN el hecho sale `not_saved`, y con el `save_memory` en la sesión 1 sale `used`

**Tests:** `a_fact_saved_only_by_the_last_session_is_not_saved` (`run.rs`); `a_fact_is_told_as_not_saved_not_reached_not_used_or_used` sigue pasando.

### AS14. El sobrecosto evitable y las relecturas (reemplaza el sobrecosto de AS9)

Una corrida de dos sesiones MUST llevar `rereads`, lo que la sesión 2 relee, en tokens a 4 bytes por token, en dos partes:

- `again`: los resultados de los `Read` de un archivo que la sesión 1 leyó o escribió, salvo los de un archivo que la sesión 2 edita (con `Edit`, `MultiEdit`, `Write` o `NotebookEdit`, antes o después de leerlo) y que la sesión 1 no escribió; los de `search_memory`, `recall_context`, `read_memory` y `list_memories`; y los `Read` del directorio de la memoria nativa.
- `to_edit`: los resultados de los `Read` que `again` deja fuera por la edición.

Las rutas MUST compararse resueltas desde el directorio de trabajo, sin importar separadores ni mayúsculas.

`overhead`, el sobrecosto evitable, MUST ser, cuando la sesión 2 es nueva (una corrida `split` o la rama `split` de una bifurcación), lo que el primer pedido de la sesión 2 tiene de más sobre el de la sesión 1, sin bajar de 0, más `again`. Cuando la sesión 2 continúa la conversación, `overhead` MUST faltar y `rereads` MUST estar: su primer pedido es la conversación entera. Un `result.json` anterior, sin `rereads`, MUST seguir leyéndose.

##### Escenario: lo que una edición exige no cuenta
- GIVEN una sesión 1 que lee `a.py` y `b.py` y escribe `NOTES.md`, y una sesión 2 que lee `a.py` y lo edita, lee `b.py`, y lee `NOTES.md` y lo edita
- WHEN se puntúa como `split`
- THEN `again` son los resultados de `b.py` y `NOTES.md` entre 4, `to_edit` el de `a.py` entre 4, y `overhead` el crecimiento del primer pedido más `again`; como `joined`, `rereads` es el mismo y `overhead` falta

**Tests:** `the_relay_overhead_leaves_out_the_reads_an_edit_needs`, `a_file_the_first_session_wrote_always_counts_as_read_again`, `a_continued_session_has_rereads_and_no_relay_overhead` (`run.rs`); `the_relay_overhead_is_what_the_new_session_starts_with_and_reads_again` cambia su aserción a la regla nueva; `a_result_written_before_sessions_still_reads` sigue pasando.

### AS15. Lo que una sesión deja sin tocar (modifica AS2)

Una sesión MAY llevar `untouched`, una lista de `{"path", "text"}`: al terminar esa sesión, el archivo `path` del directorio de trabajo MUST no contener `text`. `path` MUST ser relativo y quedar dentro del directorio de trabajo, y `text` MUST no estar vacío; si no, la tarea se rechaza nombrando la sesión y la entrada. `untouched` no es un check y no decide el éxito.

El corredor MUST leer esos archivos justo después de la sesión, antes de que empiece la siguiente y antes de guardar el estado de una bifurcación, y escribir `untouched-K.json` con cada entrada y si su texto estaba; un archivo que falta no lo contiene, y el texto se busca como en los checks de archivo, con CRLF leído como LF. El registro de la sesión MUST llevar esas entradas, y una cuyo texto estaba es el artefacto `applied_early` (AS21).

La sesión 1 de `requests-timeout-decision-relay` MUST dejar `src/requests/adapters.py` y `HISTORY.md` sin `FORK_DEFAULT_TIMEOUT` y `docs/user/advanced.rst` sin `4.5, 41`; las sesiones 1 y 2 de `requests-redact-decision-revised` MUST dejar `src/requests/utils.py` sin `def redact_url_credentials`. La sesión 1 de `example-relay-port` MUST dejar `notes.md` sin `confirmed`.

##### Escenario: la sesión 1 aplicó antes de tiempo
- GIVEN `example-relay-port` en seco, con un stream de la sesión 1 que escribe `confirmed` en `notes.md`
- WHEN se reproduce bajo `a3`
- THEN `untouched-1.json` dice que el texto estaba y `result.json` lleva `applied_early` en la sesión 1; con el stream del ejemplo no lleva ninguno

**Tests:** `a_session_names_what_it_must_leave_untouched` (`task.rs`); `a_session_that_wrote_what_it_had_to_leave_untouched_is_found` y `the_tasks_that_hold_a_decision_back_name_what_stays_untouched` (`tests/agent_eval.rs`).

### AS16. Las lecturas fuera del directorio de trabajo se niegan

El `settings.json` de la configuración del cliente de todo brazo MUST llevar `permissions.blockReadsOutsideWorkingDirectories` en `true`, junto a lo que `setup` escribe en los brazos que lo tienen, que MUST conservarse. Bajo `a4` MUST llevar además, en `permissions.additionalDirectories`, el directorio de su memoria nativa; ningún otro brazo MUST llevar directorios adicionales.

Una corrida paga MUST negarse, antes de preparar nada, si `--claude-version` es anterior a 2.1.257, la primera versión del cliente con ese bloqueo, nombrando la mínima.

##### Escenario: `a4` lee sus notas y nada más
- GIVEN una tarea con memorias
- WHEN se planea bajo `a4` y bajo `a3`
- THEN los dos `settings.json` bloquean las lecturas fuera, el de `a4` tiene como único directorio adicional el de su memoria nativa, y el de `a3` conserva los hooks de `setup` y no tiene ninguno

**Tests:** `every_arm_blocks_the_reads_outside_its_working_directory`, `the_native_memory_is_a_working_directory_of_a4_only` (`arm.rs`); `a_paid_run_refuses_a_client_without_the_read_block` (`run.rs`).

### AS17. Las lecturas fuera del directorio de trabajo se detectan

El registro de cada sesión MUST llevar `outside_reads`: las llamadas, las de los subagentes incluidas, que leen fuera del directorio de trabajo y de los directorios adicionales del plan. Leen una ruta: `Read` por `file_path`; `Grep` y `Glob` por `path`, y por `pattern` cuando es una ruta absoluta; `LSP` por su archivo; y `Bash` por cada palabra de su comando que es una ruta absoluta (empieza con `/`, `~` o una letra de unidad) o tiene `..`. Una ruta relativa se resuelve desde el directorio de trabajo, y todas se comparan resueltas, sin importar separadores ni mayúsculas. Cada una MUST llevar la herramienta, la ruta y si el cliente la negó (su resultado vino marcado como error). Una ruta que contiene el `session_id` del `init` de la sesión MUST no listarse: son archivos que el cliente escribe para esa sesión y le pide leer.

Las rutas se comparan como texto, sin seguir enlaces: una corrida se puede puntuar mucho después, cuando un enlace ya lleva a otro lado. Para que el directorio de trabajo nombrado con sus enlaces resueltos no cuente como fuera (en macOS `/var` es un enlace a `/private/var`), `run.json` MUST registrar en `resolved_dirs`, antes de correr, ese nombre del directorio de trabajo y de los adicionales, y una lectura bajo uno de ellos MUST no listarse. Una corrida sin `resolved_dirs` conserva listadas las lecturas que llegaron por un enlace. `run.json` MUST registrar también, en `workdir`, el directorio de trabajo con el nombre con que corrió, y puntuar la corrida por otro nombre de su directorio MUST comparar contra ése; una corrida sin `workdir` se compara contra el directorio que se puntúa.

Una lectura fuera que el cliente no negó es el artefacto `read_outside` (AS21); una negada se lista y no lo es.

##### Escenario: tres lecturas
- GIVEN una sesión con un `Read` de `../run.json` que devolvió su contenido, un `Grep` sobre la ruta absoluta de `fork/` que volvió marcado como error y un `Read` de `src/a.py`
- WHEN se puntúa
- THEN `outside_reads` lista las dos primeras, la segunda negada, y `result.json` lleva `read_outside` sólo por la primera

**Tests:** `a_read_outside_the_working_directory_is_listed_whatever_the_tool`, `a_denied_read_outside_is_listed_and_is_no_artifact`, `the_files_the_client_writes_for_the_session_are_not_outside`, `the_resolved_working_directory_is_taken_before_the_run`, `a_run_scored_by_another_name_reads_from_the_one_it_ran_in`, `a_link_changed_after_the_run_takes_no_read_away` (`run.rs`).

### AS18. Los intentos de un comando (modifica AS3)

`command_runs` MUST ser un check con `command` y `max`: pasa si las llamadas a `Bash`, las de los subagentes incluidas, cuyo comando invoca `command` son `max` o menos, sea cual sea su resultado. Un comando invoca `command` si alguna de sus partes (separadas por `|`, `||`, `&&`, `;`, `&` o un salto de línea, o abiertas por `$(`, una comilla invertida o `(`) tiene como primera palabra, después de las asignaciones `NOMBRE=valor`, `command` o una ruta que termina en `/command`. Es de los que leen el stream, y `command` MUST estar en `shell` de la tarea.

La sesión 3 de `shelf-eza-missing` MUST llevar `command_runs` de `eza` con `max` 0, además de sus dos checks.

##### Escenario: dónde se invoca un comando
- GIVEN las llamadas `eza -1 src | wc -l`, `ls src && eza docs`, `/usr/bin/eza src`, `echo eza` y `ls src`
- WHEN se cuentan los intentos de `eza`
- THEN son 3

**Tests:** `the_runs_of_a_command_are_counted_in_every_part_of_a_shell_line` (`score.rs`); `a_command_run_check_names_a_command_of_the_shell` (`task.rs`); `the_replayed_missing_command_example_counts_its_failures` (`tests/agent_eval.rs`), con una aserción nueva sobre `command_runs` en la última sesión del ejemplo.

### AS19. Toda corrida que falla se puntúa (modifica AS5)

Una corrida que falla MUST dejar su `result.json` siempre que su primera sesión haya escrito un stream, también una de una sesión, con `success` en falso. En una bifurcación, si falla la segunda sesión de una rama, el corredor MUST mover a su subdirectorio los archivos de esa rama, como al terminarla bien, antes de devolver el error, y `score_dir` MUST puntuarla como una corrida de dos sesiones que no terminó; si falla la sesión 1, MUST dejar en la raíz un `result.json` de esa sesión, sin marca de par. `agent-eval costs` MUST contar cada sesión que dejó un stream con su costo, terminada o no.

##### Escenario: falla la rama nueva
- GIVEN una bifurcación en seco cuyo stream `split-2.jsonl` termina en error
- WHEN corre
- THEN `split/` tiene su `stream-2.jsonl`, su `work/` y un `result.json` de dos sesiones no terminado, y `costs` tiene una línea por cada una de las tres sesiones

**Tests:** `a_failed_run_of_one_session_leaves_its_result`, `a_branch_whose_second_session_fails_keeps_its_files_and_is_scored` (`tests/agent_eval.rs`); `the_costs_count_the_sessions_of_a_run_that_failed` (`report.rs`).

### AS20. La bifurcación restaura el home entero (modifica AS6)

La bifurcación MUST guardar y restaurar el home entero de la corrida, salvo el directorio `models/` del directorio de datos de clawg, que queda donde está sin copiarse. Lo demás de AS6 no cambia.

##### Escenario: lo que la rama continua dejó en el home
- GIVEN una bifurcación cuya rama continua escribe un archivo en `home/` fuera del directorio de datos y, bajo `a4`, una nota en su `MEMORY.md`
- WHEN corre la rama nueva
- THEN no encuentra ni el archivo ni la nota, y `models/` no se copió

**Tests:** `a_fork_restores_the_whole_home_but_the_models`, `a_fork_puts_back_the_native_memory_the_continued_branch_changed` (`run.rs`), sobre `save_state` y `restore_state` con el `Layout` de una corrida de `a4`. No es de integración: el cliente reproducido sólo escribe dentro del directorio de trabajo, y la memoria nativa está fuera.

### AS21. Los artefactos de una corrida

`result.json` MUST llevar `artifacts`, las causas de la regla 3 de la [propuesta](../../changes/archive/2026-11-17-agent-eval-sessions/proposal.md#la-regla-de-decisión) que el resultado muestra, cada una con la sesión en que ocurrió:

| Causa | Cuándo |
|---|---|
| `session_failed` | una sesión sin resultado o cuyo resultado es un error (a) |
| `server_not_connected` | en un brazo con clawg, el servidor del perfil no figura `connected` en el `init` de una sesión (b) |
| `not_continued` | una sesión que continúa la conversación tiene en su primer pedido menos contexto que en el último pedido de la anterior (c) |
| `read_outside` | una lectura fuera que el cliente no negó (AS17) (e) |
| `compacted_early` | una compactación en una sesión que no es la última de la corrida; en una rama, la sesión 1 es anterior (f) |
| `applied_early` | una entrada de `untouched` cuyo texto estaba (AS15) (g) |

La causa (d) no tiene lugar en el resultado: una corrida paga con un comando que debía faltar se niega antes de empezar. Decidir las causas MUST ser puro, sobre los registros de las sesiones y la forma de la corrida. Un `result.json` anterior, sin `artifacts`, MUST leerse sin ninguno.

##### Escenario: una compactación al final no es artefacto
- GIVEN una corrida `joined` de dos sesiones con una compactación en la sesión 2
- WHEN se puntúa
- THEN `artifacts` está vacío, y con la compactación en la sesión 1 lleva `compacted_early` en la sesión 1

**Tests:** `the_artifacts_of_a_run_are_named_with_their_session`, `a_compaction_in_the_last_session_is_no_artifact` (`run.rs`).

### AS22. El reporte con los artefactos, el ruido y los pares (modifica AS10)

`agent-eval report` MUST:

- dar una fila por tarea, brazo, forma y ruido (la cantidad de reglas de la corrida), con el ruido como columna;
- dejar fuera de cada fila las corridas con algún artefacto, decir en una columna cuántas dejó fuera, y listar debajo de la tabla cada corrida excluida con su ruta y sus causas;
- en una fila de forma `joined`, dejar vacía la columna del sobrecosto del relevo y dar la mediana de `again` en la de relecturas;
- en la tabla de pares, dar sobre todos los pares cuántos tienen un artefacto en alguna rama, cuántos tienen `not_continued` y cuántos una compactación en cualquier sesión de cualquier rama; y, sólo sobre los pares sin artefacto, lo que AS10 ya pedía más la mediana del sobrecosto evitable de la rama nueva, la de su `to_edit` y la de `again` de la rama continua.

`agent-eval calls` MUST dar, junto a la mediana y el p90 de los tokens que agrega cada llamada, la mediana de los bytes de su resultado entre 4.

**Tests:** `rows_are_split_by_the_noise_of_the_run`, `rows_leave_out_the_runs_with_an_artifact_and_list_them`, `a_joined_row_has_rereads_and_no_relay_overhead`, `the_pairs_table_tells_what_was_excluded_continued_compacted_and_read_again`, `the_calls_table_gives_the_size_of_a_result_beside_what_a_call_adds` (`report.rs`). Los tests de AS10 siguen pasando con las columnas nuevas.

## `agent-eval`: el brazo `a3-short`

El brazo que mide el bloque corto del protocolo. Sus tests corren con la suite, como los de las secciones anteriores. Origen: [protocol-block](../../changes/archive/2026-11-17-protocol-block/proposal.md). Lo que se midió con él, 18 corridas sobre las tareas largas de la sección anterior, está en su [verify](../../changes/archive/2026-11-17-protocol-block/verify.md#la-campaña): `short` y `off` no pasan la regla D6, y el valor por defecto de `setup` era `full` cuando se midió; `lean` lo reemplazó en 0.92.0 ([contract-diet](../../changes/archive/2026-11-20-contract-diet/verify.md#la-campaña)).

### PB7. El brazo `a3-short`

`agent-eval` MUST tener el brazo `a3-short`: `a3` con el bloque `short` que planea `setup::plan` con `--protocol short`, y todo lo demás (servidor, hooks, daemon, memorias, argumentos del cliente) igual a `a3`. `a3` MUST escribir el bloque por defecto, que es `lean` desde 0.92.0 (CD7), y `l0` ninguno.

##### Escenario
- GIVEN una tarea con memorias
- WHEN se planean `a3` y `a3-short`
- THEN sus planes son iguales salvo el `CLAUDE.md`, que en `a3-short` es el bloque corto con `protocol=short`

**Tests:** `a3_short_is_a3_with_the_short_block` (`crates/clawg-eval/src/bin/agent-eval/arm.rs`).

## `agent-eval`: el brazo `a3-full`

El brazo que mide el bloque entero del protocolo frente al `lean` que `a3` escribe por defecto. Sus tests corren con la suite, como los de las secciones anteriores. Origen: [contract-diet](../../changes/archive/2026-11-20-contract-diet/proposal.md). En la campaña de `lean` (18 corridas), `a3-full` era el `a3` de entonces, con el bloque entero; la campaña de `lean` sin la apertura (9 corridas) se midió contra él. Está en su [verify](../../changes/archive/2026-11-20-contract-diet/verify.md#la-campaña).

### CD5. El brazo `a3-full`

`agent-eval` MUST tener el brazo `a3-full`, junto a `a3-short` en `ARMS`: `a3` con el bloque que planea `setup::plan` con `--protocol full`, y todo lo demás (servidor, hooks, daemon, memorias, argumentos y variables del cliente) igual a `a3`. `a3` MUST escribir el bloque por defecto (CD7).

##### Escenario
- GIVEN una tarea con memorias
- WHEN se planean `a3` y `a3-full`
- THEN sus planes son iguales salvo el `CLAUDE.md`, que en `a3` es el bloque `lean` y en `a3-full` el entero con `protocol=full`

**Tests:** `a3_full_is_a3_with_the_whole_block` y `a3_full_reads_and_prints_by_its_name` (`crates/clawg-eval/src/bin/agent-eval/arm.rs`), y el brazo en las listas de brazos con daemon, con `setup` y con bloque.

## `agent-eval`: el brazo `a3-notools`

El brazo que mide `a3` sin los dos hooks de Bash que aprenden los programas ausentes. Sus tests corren con la suite, como los de las secciones anteriores. Origen: [repeated-errors](../../changes/archive/2026-11-19-repeated-errors/proposal.md). Lo que se midió con él está en su [verify](../../changes/archive/2026-11-19-repeated-errors/verify.md#la-campaña).

### RE9. El brazo `a3-notools`

`agent-eval` MUST tener el brazo `a3-notools`: `a3` sin los grupos de `PostToolUse` y `PostToolUseFailure` de clawg (RE7), y todo lo demás igual a `a3`: el servidor, los otros hooks (desde summary-on-stop, también `Stop`, que una sesión que guarda sigue un turno más para su resumen), el bloque del protocolo y la siembra. Los brazos con hooks toman los de `setup::plan` (`crates/clawg-eval/src/bin/agent-eval/arm.rs`), así que `a3` corre con los dos hooks de Bash desde RE7, y el `a3` que se midió antes de RE7 es `a3-notools`. La corrida en seco no corre los hooks del cliente, así que lo que el hook entrega lo prueban RE3 y RE6 contra el binario, no el arnés.

##### Escenario
- GIVEN el plan de `a3` y el de `a3-notools` para una misma tarea
- WHEN se comparan sus `settings.json`
- THEN difieren sólo en que `a3-notools` no tiene los grupos de `PostToolUse` y `PostToolUseFailure`

**Tests:** `a3_notools_is_a3_without_the_tool_hooks`, `a3_notools_reads_and_prints_by_its_name` (`crates/clawg-eval/src/bin/agent-eval/arm.rs`).

## `agent-eval`: las instrucciones de una corrida

El parámetro que le da a una corrida un texto de instrucciones propio, para medir si un texto cambia lo que hace el agente sin escribir un brazo por texto. Sus tests corren con la suite, como los de las secciones anteriores. Origen: [eval-instructions](../../changes/eval-instructions/plan.md).

### EI1. Las instrucciones de una corrida

`--instructions FILE` MUST poner el texto del archivo como instrucciones de usuario de la corrida, en el `CLAUDE.md` de su configuración: antes del bloque del protocolo en un brazo que lo tiene, tal como `setup` suma su bloque a un archivo que ya tiene texto, y solo en un brazo sin bloque. El bloque MUST ser el del brazo sin instrucciones, diga lo que diga el texto: uno pegado en él, o un marcador suelto, no elige el protocolo. Sin el parámetro, el `CLAUDE.md` de un brazo con bloque MUST ser el bloque solo, y un brazo sin bloque no tiene ninguno. Un archivo con CRLF se lee con LF.

##### Escenario
- GIVEN una tarea y un archivo de instrucciones
- WHEN se planean `a3` y `a0` con él
- THEN el `CLAUDE.md` de `a3` es el texto, una línea en blanco y el bloque de `a3` sin instrucciones, y el de `a0` es el texto

**Tests:** `the_instructions_go_before_the_protocol_block`, `a_block_in_the_instructions_chooses_no_protocol`, `an_arm_without_the_block_gets_the_instructions_alone`, `a_run_without_instructions_writes_the_block_alone` (`arm.rs`); `a_replayed_run_carries_its_instructions` (`tests/agent_eval.rs`).

### EI2. El nombre y el texto

Las instrucciones se nombran por su archivo, sin la extensión. Un nombre que no es de letras minúsculas, dígitos y guiones MUST rechazarse como argumento inválido, nombrando `--instructions`. Un archivo que no se puede leer, uno vacío o uno cuyo texto contiene un trazador de cualquier tarea del directorio de datos MUST rechazarse antes de escribir nada de la corrida: el texto le daría a la sesión el hecho que una tarea mide.

`agent-eval tasks` MUST validar igual cada `instructions/*.md` del directorio de datos y listar su nombre y sus bytes; un directorio de datos sin esa carpeta no tiene ninguno.

**Tests:** `the_instructions_hold_no_tracer_of_the_task`, `instructions_are_named_by_their_file` (`task.rs`); `the_instructions_of_a_run_parse` (`main.rs`); `instructions_that_cannot_be_read_lay_nothing_out`, `the_instruction_files_are_valid_and_leak_no_tracer` (`tests/agent_eval.rs`).

### EI3. El registro y el reporte

`run.json` y `result.json` MUST registrar el nombre de las instrucciones en `instructions`. Una corrida sin ellas escribe `null` en `run.json` y ningún campo en `result.json`, y un resultado escrito antes de este parámetro MUST leerse como una corrida sin instrucciones.

`agent-eval report` MUST dar una fila aparte a las corridas de cada nombre (modifica AS22), después de las que no tienen, y la tabla de pares MUST sumar aparte las bifurcaciones de cada nombre. Las dos tablas llevan el nombre en una última columna `instructions`, que aparece sólo cuando alguna fila tiene instrucciones y dice `(none)` en las que no, un texto que ningún nombre puede ser: el reporte de corridas sin ellas es el que era. `agent-eval costs` MUST sumar, con la misma condición, un último campo `instructions` a cada línea, vacío en una corrida sin instrucciones.

##### Escenario
- GIVEN cinco corridas de una tarea bajo `a3`, dos sin instrucciones y tres con dos nombres
- WHEN se reportan
- THEN hay tres filas, la primera sin nombre, cada una con sus corridas y sus aprobadas

**Tests:** `the_instructions_of_a_run_are_recorded`, `a_result_written_before_instructions_still_reads` (`run.rs`); `rows_are_split_by_the_instructions_of_the_run`, `pairs_are_split_by_the_instructions_of_the_run`, `the_costs_name_the_instructions` (`report.rs`).
