# tokenizer-footprint — Plan

Corre en: local (Windows) · Necesita a la persona: no para medir; sí para decidir qué sigue si la puerta pasa

**Tamaño: mediano.** Este plan es sólo el paso 0 de la [exploración](exploration.md): medir. No cambia nada de lo que hace clawg: no toca datos guardados, ranking, recuperación ni el contrato MCP. Lo único que agrega es un binario de test ignorado. Un tokenizer propio (enfoque B) cambiaría el contrato de embedding, sería un cambio grande y quedó fuera de este alcance: si la puerta lo justifica, se le pregunta a la persona y lleva su propio plan.

## Problema

El daemon con el modelo suelto sigue cargando el tokenizer de `multilingual-e5-small`. Se parsea una vez (`Tokenizer::from_bytes`, `crates/clawg-core/src/memory/embedding/model_download.rs:178`) y queda en una `OnceCell` toda la vida del proceso (`crates/clawg-core/src/runtime.rs:157`). Medido con el embedder falso y sólo `tokenizer.json`, el daemon ocupa 264,2 MB privados en Windows (`openspec/changes/archive/2026-10-17-embedder-idle-unload/verify.md:102`) y 284,6 MB de `RssAnon` en Linux (`:186`). Sin el archivo ocupa de 6 a 9 MB (`:82`). No se lo puede soltar con el modelo, porque en Windows reparsearlo fragmenta el heap (`:70`).

Nadie midió de qué están hechos esos ~255 MB. El archivo pesa 17.082.730 bytes y su modelo es un Unigram con 250.002 piezas (2.581.345 bytes de texto en UTF-8). `Unigram::from` (`tokenizers-0.22.2/src/models/unigram/model.rs:96-140`) arma tres cosas:

- `vocab: Vec<(String, f64)>`, una `String` por pieza (`:20-23`);
- `token_to_ids: AHashMap<String, u32>`, con otra copia de cada pieza (`:118`);
- un `Trie<u8>` en el que cada nodo tiene su propio `AHashMap<u8, Node>` (`trie.rs:79-82`), armado pieza por pieza (`model.rs:119`).

Los prefijos de bytes distintos de las piezas dan 782.760 nodos, y 594.676 de ellos tienen hijos, contando la raíz (se contaron con un guion sobre el archivo, no con código de clawg). Si cada nodo con hijos asigna su propia tabla, el trie explica el millón largo de asignaciones que vio 46 y la mayor parte del peso. Eso es una sospecha: este plan la mide.

## Objetivo y fuera de alcance

**Objetivo:** saber cuántos bytes ocupa cada parte del tokenizer parseado y si una representación compacta del modelo Unigram bajaría el piso del daemon en al menos 150 MB. Es la puerta que fijó la persona antes de medir. Sirve al objetivo 1 del producto: guardar y clasificar memorias con un costo de proceso razonable.

**Fuera de alcance:**

- Escribir un `Model` compacto (B) o proponer un arreglo upstream (C). Si la puerta pasa, se le pregunta a la persona.
- Cambiar cómo se carga o se suelta el tokenizer o el modelo.
- Cualquier cambio en `crates/clawg-core/src/` o `crates/clawg-cli/`.
- Medir en Linux, por la razón que da **Decisión**.

## Hecho

- H1. Dado el contador de asignaciones del binario, cuando el hilo que mide crea un `Vec<u8>` con capacidad para 1.000 bytes, entonces el contador MUST sumar 1.000 bytes y una asignación vivas, y al soltarlo MUST volver a cero → `tokenizer_footprint::the_counter_sees_one_allocation_of_its_thread`
- H2. Dado el contador, cuando otro hilo asigna, entonces el contador del hilo que mide MUST NOT moverse → `tokenizer_footprint::the_counter_ignores_other_threads`
- H3. Dadas las piezas `a`, `ab` y `b`, cuando se cuentan los nodos del trie, entonces MUST dar 3 nodos sin la raíz, y 2 con hijos, contando la raíz → `tokenizer_footprint::the_trie_nodes_are_the_distinct_byte_prefixes`
- H4. Dado un vocabulario de n piezas que suman b bytes, con t nodos sin la raíz, cuando se estima el Unigram compacto, entonces la estimación MUST ser `b + 4·(n+1) + 8·n + 12·(t+1)` bytes → `tokenizer_footprint::the_compact_estimate_follows_its_formula`
- H5. Dado `CLAWG_E5_MODEL_DIR` sin definir, cuando corre la medición, entonces MUST fallar con un mensaje que nombra la variable → `tokenizer_footprint::the_parsed_tokenizer_is_measured_by_part` (ignorado; se comprueba corriéndolo sin la variable)
- H6. Dado el `tokenizer.json` del modelo, cuando la medición suelta cada estructura que armó, entonces los bytes vivos del hilo MUST volver al valor de antes de armarla → la misma medición
- H7. Dado el modelo, cuando se mide, entonces el vocabulario, el mapa y la caché vacía, sumados, MUST NOT pasar el total del `Unigram` → la misma medición
- H8. Dado el modelo, cuando termina la medición, entonces MUST imprimir una tabla con el SHA-256 del archivo, cada parte en bytes y asignaciones, el pico del parse, el ahorro estimado y el veredicto de la puerta → la misma medición, y su salida queda bajo **Verificación**
- No cambia nada fuera de `crates/clawg-core/tests/tokenizer_footprint.rs` (nuevo), la entrada `[[test]]` de `crates/clawg-core/Cargo.toml` y esta carpeta. `Cargo.lock` no cambia: no hay dependencias nuevas.
- No se afloja ni se borra ningún test existente.

## Medición

Todo se mide con un asignador global propio del binario de test (`#[global_allocator]` sobre `std::alloc::System`). Cuenta sólo las asignaciones del hilo que mide: un `thread_local!` con un `Cell` sin destructor lo enciende, y así los otros tests del mismo binario no ensucian la cuenta. Lleva los bytes pedidos vivos, las asignaciones vivas y el pico de bytes. Un `realloc` mueve los bytes y no la cantidad. Los bytes son los que pide Rust, sin lo que agrega el asignador del sistema por cada bloque.

Antes de medir se parsea el archivo una vez y se suelta, para que lo que se inicializa una sola vez en el proceso no se cuente como parte del tokenizer. Cada medición arma su estructura, lee el contador, la suelta y comprueba que el contador vuelve (H6).

| Fila | Qué se arma | Qué se lee |
|---|---|---|
| M1 | `Tokenizer::from_bytes` sobre el archivo, como `model_download.rs:178` | bytes y asignaciones que quedan, y el pico durante el parse |
| M2 | `tokenizers::models::unigram::Unigram::from(vocab, Some(unk_id), false)` con el `model.vocab` y el `unk_id` del archivo (`byte_fallback` no está en el archivo, así que es `false`) | el modelo solo |
| M3 | El `Vec<(String, f64)>` de las mismas piezas | el vocabulario |
| M4 | Un `std::collections::HashMap<String, u32>` vacío al que se le insertan las mismas piezas, una por una, como en `model.rs:102` y `:118` | el mapa. Es el mismo `hashbrown` que `AHashMap`, con la misma tabla y el mismo crecimiento; sólo cambia el estado del hasher, que vive dentro del mapa y no en la tabla |
| M5 | Un `HashMap<String, Vec<String>>` con capacidad para 10.000, como la caché vacía (`tokenizers-0.22.2/src/utils/cache.rs:52-55`) | la caché |
| Trie | M2 − M3 − M4 − M5 | el trie, por diferencia |
| Resto | M1 − M2 | el normalizador, el pre-tokenizador, el post-procesador y los tokens agregados |

**La estimación compacta, fijada antes de medir.** Un Unigram compacto guarda las piezas en un solo buffer (b bytes), los n+1 límites en `u32` (4·(n+1)), los puntajes en `f64` (8·n) y el trie como arreglos planos: por nodo, el byte, el índice del primer hijo y el id de la pieza si la hay, 12 bytes con la raíz incluida (12·(t+1)). El id de una pieza se encuentra recorriendo el trie, así que no lleva mapa. Con los conteos de hoy son 2.581.345 + 1.000.012 + 2.000.016 + 9.393.132 = 14.974.505 bytes. La fórmula queda fija aunque los conteos cambien.

**Ahorro y puerta.** El ahorro estimado es M2 menos la estimación compacta, en bytes pedidos. La puerta pasa si el ahorro llega a **150 MiB (157.286.400 bytes)**. Se toma la lectura más estricta de los 150 MB que fijó la persona. Contar bytes pedidos deja afuera lo que el asignador del sistema agrega por bloque. Una representación compacta casi no tiene bloques, así que ese agregado también se ahorra, y la puerta sólo puede quedarse corta, nunca pasar de más.

- **Pasa:** se registra y se le pregunta a la persona si se planifica B (y C en paralelo) como un cambio grande aparte. Esta carpeta no se archiva hasta su respuesta.
- **No pasa:** se cierra con lo medido (D) y se archiva.

**Para comparar con el daemon** (informativo, no decide la puerta): se mide de nuevo en Windows el daemon con `CLAWG_TEST_EMBEDDER=fake`, un `CLAWG_TEST_HOME` temporal y sólo `tokenizer.json`, con el build debug de `target-test`, como en 46 (`verify.md:102`). La diferencia entre esos privados, el daemon sin el archivo y M1 es lo que el heap de Windows agrega a las asignaciones del tokenizer.

## Decisión

**La medición queda en el repositorio, como un binario de test ignorado propio.**

- **Elegido:** `crates/clawg-core/tests/tokenizer_footprint.rs`, declarado como su propio `[[test]]`, porque un `#[global_allocator]` vale para todo el binario y no puede entrar en `integration`. Usa sólo `tokenizers`, `serde_json` y `sha2`, que ya son dependencias de `clawg-core`, así que no enlaza el resto del árbol. Se vuelve a correr con un comando cuando suba `tokenizers` o si se toma B. Cuesta un `unsafe impl GlobalAlloc` de unas 30 líneas y un binario chico más en la suite.
- **Un test temporal que no se commitea**, como el de ram-footprint-gates (`openspec/changes/archive/2026-10-29-ram-footprint-gates/exploration.md:131`): no deja código, pero la medición no se puede repetir.
- **Un binario de `clawg-eval`:** suma `tokenizers` como dependencia de `clawg-eval`, y el asignador contador valdría para todo ese binario.

**No se mide en Linux.** El código que corre es el mismo y los punteros miden lo mismo, así que los bytes que pide Rust son iguales en los dos sistemas. El sistema sólo cambia lo que el asignador agrega por bloque, y eso deja la puerta del lado estricto, como dice **Medición**. Para Linux ya está la línea de base del daemon (`verify.md:186`).

**La medición no compara el SHA-256 con el fijado.** Lo imprime, y **Verificación** lo compara con `TOKENIZER_JSON_SHA256` (`model_download.rs:65-66`). La constante no es pública fuera de `clawg-core`, y copiarla en el test la duplicaría al lado del contrato que ya la fija (`the_embedding_contract_is_pinned`).

## Pasos

1. Los tests H1 a H4, que fallan porque el binario no existe → el binario con el asignador contador, `trie_nodes` y `compact_estimate`, y su entrada en `Cargo.toml`. Commit `test(tokenizer): count the allocations of one thread and estimate a compact unigram`.
2. La medición ignorada (H5 a H8), que primero se corre sin la variable para verla fallar → M1 a M5, la tabla y el veredicto. Commit `test(tokenizer): measure what each part of the parsed tokenizer holds`.
3. La medición con el `tokenizer.json` fijado y el daemon de comparación, sin código. La salida, la comparación y el veredicto se escriben bajo **Verificación**. Commit `docs(openspec): record what the tokenizer holds`.
4. La suite y los dos clippy, una vez, sobre el último commit. Después, `clawg review`.
5. Según la puerta: si no pasa, se archiva y se sube la minor. Si pasa, se le pregunta a la persona.

## Registro

- 2026-12-04: la persona despertó el cambio, que estaba dormido desde el 2026-11-22, y eligió «sólo medir». Fijó la puerta en 150 MB antes de medir.
- 2026-12-04: la persona aprobó el plan tal como está, con sus tres decisiones: la medición queda en el repositorio, no se mide en Linux y la puerta es de 150 MiB.
- Pasos 1 y 2 en `a5b84811` y `5a9e9679`. Desvío en el paso 2: M2 y M3 clonan el vocabulario con `clone()` en vez de `to_vec()`; ocupan lo mismo.
- Paso 3: el daemon de comparación tuvo arranques que no leen `tokenizer.json`, por una carrera que sólo existe con el embedder de prueba. Se dejaron afuera, y la causa está en **Verificación**. No se cambia el código: está fuera de alcance y no afecta a producción.
- Revisión: `clawg review` no pudo correr, porque la cuenta de Cursor llegó a su límite de uso hasta el 2026-12-23 (sesión `481c5e5d`, veredicto NONE). La tomó `change-reviewer`, como pide el flujo sin el CLI de Cursor.
- Desvío por la revisión: se tocó también `docs/reference/testing.md`, que el criterio «No cambia nada fuera de…» dejaba afuera. Era un hueco del plan: la referencia decía que el único binario propio de clawg-core era `e5_golden`.
- 2026-12-04: con la puerta pasada, la persona decidió no hacer nada ahora. Pidió anotar las opciones con datos verificados, empezando por proponer el arreglo upstream o partir de un fork mantenido por otros, sin escribir algo desde cero. Quedaron bajo **Verificación**, en «Lo que sigue, para más adelante». El cambio se archiva con lo medido, y la idea va a `ideas.md` sin abrir una carpeta, por el tope de dos cambios abiertos del roadmap.

## Verificación

### La medición (H5 a H8)

El 2026-12-04, en Windows 11 x86_64, build debug en `target-test`, `tokenizers` 0.22.2. El `tokenizer.json` se bajó de `HF_BASE_URL` a un directorio temporal; su SHA-256, `0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39`, es el de `TOKENIZER_JSON_SHA256` (`model_download.rs:65-66`). No se abrió ningún perfil real.

- Sin `CLAWG_E5_MODEL_DIR`, `cargo test -p clawg-core --test tokenizer_footprint --target-dir target-test -- --ignored` falla con `CLAWG_E5_MODEL_DIR must name the directory that holds tokenizer.json` (H5).
- Con la variable, `CLAWG_E5_MODEL_DIR=<dir> cargo test -p clawg-core --test tokenizer_footprint --target-dir target-test -- --ignored --nocapture` pasa. Cada estructura devuelve al soltarse lo que tomó (H6), y el vocabulario, el mapa y la caché juntos entran en el Unigram (H7). La tabla que imprime (H8):

250.002 piezas, 2.581.345 bytes de texto, 782.760 nodos del trie sin la raíz y 594.676 con hijos.

| Parte | Bytes pedidos | | Bloques |
|---|---|---|---|
| Tokenizer (M1) | 245.855.943 | 234,5 MiB | 1.094.747 |
| Unigram (M2) | 244.808.934 | 233,5 MiB | 1.094.683 |
| Vocabulario (M3) | 10.581.409 | 10,1 MiB | 250.003 |
| Mapa (M4) | 19.882.865 | 19,0 MiB | 250.003 |
| Caché vacía (M5) | 802.832 | 0,8 MiB | 1 |
| Trie (M2 − M3 − M4 − M5) | 213.541.828 | 203,6 MiB | 594.676 |
| Resto (M1 − M2) | 1.047.009 | 1,0 MiB | 64 |

- El pico durante el parse es 245.868.407 bytes, prácticamente lo que queda retenido: el parse casi no deja nada temporal.
- **El trie es el 87 % del modelo.** Tiene exactamente un bloque por cada nodo con hijos: la tabla `AHashMap<u8, Node>` de ese nodo (`trie.rs:79-82`), con 359 bytes de media. El vocabulario y el mapa, con una `String` por pieza cada uno, suman 29 MiB.
- **Estimación compacta:** 14.974.505 bytes (14,3 MiB). **Ahorro estimado:** 229.834.429 bytes (219,2 MiB), frente a una puerta de 157.286.400 (150 MiB). **La puerta pasa.**

### El daemon, para comparar

El mismo día y el mismo build: `target-test/debug/clawg.exe` de `cargo test --workspace --no-run --target-dir target-test`, con `serve --profile dev --port 0`, `CLAWG_TEST_EMBEDDER=fake`, `RUST_LOG=info` y un `CLAWG_TEST_HOME` temporal nuevo en cada corrida, que se borró después. Sólo se agregó el `tokenizer.json` fijado. Cada lectura es `PrivateMemorySize64` del `pid` que da `/health`: cinco lecturas, una por segundo, 30 s después de arrancar. Cada daemon se paró con `clawg stop` en su propio home.

| Daemon | Privados (MiB) |
|---|---|
| Sin `tokenizer.json`, 3 corridas | 7,3 · 7,7 · 7,2 |
| Con `tokenizer.json` parseado, 4 corridas | 263,8 · 263,7 · 263,4 · 265,3 |

- El tokenizer suma unos **256 MiB** de privados: la mediana con el archivo, 263,8, menos la mediana sin él, 7,3. Coincide con la línea de base de 46 (264,2, `archive/2026-10-17-embedder-idle-unload/verify.md:102`).
- Los bytes pedidos son 234,5 MiB (M1), así que el heap de Windows agrega unos **22 MiB**, unos 21 bytes por cada uno de los 1.094.747 bloques. Casi todos esos bloques son del trie, del vocabulario y del mapa: una representación compacta ahorraría también la mayor parte de ese agregado.
- **Lo que daría B en el daemon, estimado:** de unos 264 MiB a unos 30 MiB con el modelo suelto (7 del daemon, 15 del Unigram compacto, 1 del resto y unos pocos MiB de la caché y de lo que agregue el heap). No está medido: lo mediría el plan de B.

**Una carrera del embedder de prueba.** En 5 de 12 arranques con el archivo presente no aparece `tokenizer.json parsed` y el daemon queda en unos 8 MiB. Esas corridas se dejaron afuera de la tabla. Con `CLAWG_TEST_EMBEDDER=fake`, la carga del modelo falso llena la celda compartida con el tokenizer de palabras de los tests (`crates/clawg-core/src/memory/upkeep/bootstrap.rs:479`). Si llega antes que el worker de ingesta, el `get_or_try_init` del worker encuentra la celda llena y no lee el archivo (`crates/clawg-core/src/memory/ingest/worker.rs:1213`). Seis arranques con `RUST_LOG=debug` lo confirman: los tres sin la línea de parse terminan el bootstrap sin parsear, y los seis tienen la ingesta en 0 pendientes y 0 fallidos. En producción no pasa, porque la carga real del modelo parsea el mismo `tokenizer.json` en la misma celda. Para medir el daemon con el procedimiento de 46 hay que quedarse sólo con las corridas cuyo log tiene la línea de parse.

### Controles de cierre

En Windows, sobre `2db101b3`, con `--target-dir target-test`: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo clippy -p clawg-cli -- -D warnings` salen con código 0. La suite pasa, con la medición nueva ignorada. Después de los arreglos de la revisión se volvieron a correr los tests y el clippy del binario tocado, y la medición: las mismas cifras.

### Revisión

Una ronda de `change-reviewer`, veredicto **WARNINGS**. Volvió a correr la medición con su propia copia del archivo y obtuvo las mismas cifras, y comprobó H1 a H8 y las citas de `tokenizers`.

| Hallazgo | Qué se hizo |
|---|---|
| WARNING: `docs/reference/testing.md:35` decía que el único binario propio de clawg-core era `e5_golden` | Corregido: nombra `tokenizer_footprint`, por qué tiene binario propio y cómo se corre |
| SUGGESTION: la **Decisión** no nombraba `sha2` | Corregido |
| SUGGESTION: `state.yaml` seguía en `apply` | Pasó a `verify` |
| SUGGESTION: la tabla impresa usaba los ids de fila del plan (M1 a M5) | Corregido: cada fila se nombra por lo que mide (`4b3738fa`) |
| SUGGESTION: la carrera del embedder de prueba (`bootstrap.rs:479` frente a `worker.rs:1213`) | Sin cambio: está fuera de alcance, no afecta a producción y queda descrita arriba |

### Lo que sigue, para más adelante

La puerta pasó, pero no se hace ahora. La persona pidió dejar anotadas las opciones con datos, mirar primero qué hay mantenido por otros (proponerlo upstream o partir de un fork) antes de escribir algo desde cero, y dejar la decisión para otro momento. Todo lo de abajo se verificó el 2026-12-04, contra el repositorio upstream con la API de GitHub o con un cálculo sobre el `tokenizer.json` fijado.

**El cálculo del trie se validó contra la medición.** Un modelo del crecimiento de `hashbrown`, con las 594.676 cantidades de hijos de cada nodo, da 213.541.828 bytes: exactamente lo medido. Con el mismo modelo, el trie con los hijos en un `Vec<(u8, Node)>` ocuparía:

| Hijos en `Vec` | Trie | Ahorro sobre el Unigram | ¿Pasa la puerta? |
|---|---|---|---|
| Como crece al hacer `push` (capacidad mínima 4) | 94,5 MiB | 109,1 MiB | No |
| Con la capacidad justa (un `shrink_to_fit` al terminar de armarlo) | 29,9 MiB | 173,7 MiB | Sí |
| Un Unigram compacto propio (la estimación de **Medición**) | — | 219,2 MiB | Sí |

El 86 % de los nodos con hijos (512.986) tiene uno solo, y el `Vec` reserva lugar para 4. Por eso importa la capacidad justa. Esta tabla corrige la cifra de «unos 160 MiB» que se dio de palabra para la vía upstream.

**Dónde está el código upstream.** Es `huggingface/tokenizers` en GitHub (Apache-2.0). En la línea 0.x, el trie está en `tokenizers/src/models/unigram/trie.rs`, y las versiones 0.22.2, 0.23.2 y 0.23.3 guardan una `AHashMap` por nodo. En `main`, la línea 1.0 (etiquetas `v1.0.0-rc.0` a `v1.0.0-rc.5`) lo movió a `tokenizers/tk-encode/src/models/unigram/trie.rs`, todavía con una `AHashMap` por nodo.

**Lo que ya se propuso upstream:**

- **PR #2039**, «perf(unigram): pre-size token map and replace per-node HashMap with Vec»: es este mismo arreglo, para la 0.22.2. Pasa los hijos a `Vec<(Label, Node)>` sin ajustar la capacidad, así que daría la primera fila de la tabla. Un mantenedor lo cerró sin mergear y sin comentario el 2026-09-18, cuando el código ya se había mudado a `tk-encode`.
- **PR #2786**, «Optimize unigram performance with E-step and trie enhancements»: está abierto, como borrador, con `mergeable_state` en `blocked`. Reemplaza el trie del Unigram de `tk-encode` por un double-array de `yada`, que `tk-encode` ya usa para `wordpiece`. El 2026-11-27 un mantenedor escribió que queda para después de la v1 y que, para mergearlo, necesita una prueba de que la salida es la misma de antes. Si entra, llega sólo con `tokenizers` 1.x, y pasar de 0.22 a 1.x es una migración de API que no se midió.

**Otras librerías mantenidas, descartadas:**

- `rust-tokenizers` (`guillaume-be/rust-tokenizers`): su Unigram de SentencePiece guarda un `HashMap<char, TrieNode>` por nodo (`main/src/vocab/sentence_piece_unigram_model.rs:35-41`). Tiene el mismo problema.
- `kitoken` (`Systemcluster/kitoken`): no tiene trie, pero su Unigram combina primero las piezas de mayor puntaje (`src/encoder/unigram.rs`, el comentario de `encode_unigram`), no busca la segmentación de Viterbi. Daría otros tokens que `tokenizers` y, con ellos, otros vectores.

**Las opciones:**

1. **Un fork de `tokenizers` 0.22.2 con los hijos en `Vec` y la capacidad justa**, enchufado con `[patch.crates-io]` a un commit fijo de un repositorio git. Es el parche del #2039 (+43/−6 líneas) más el ajuste de capacidad. Ahorra unos 174 MiB y no toca el Viterbi ni el orden de los resultados: `common_prefix_search` recorre los bytes del texto, no el orden de los hijos. Funciona porque clawg se publica como binarios de GitHub y no en crates.io (`docs/reference/release.md:6`), y CI construye con `--locked`. El costo es mantener el fork a la par de cada versión de `tokenizers` que se tome. Se prueba con `e5_golden` sin cambios y con este mismo test de medición.
2. **Proponerlo upstream**, sin código propio. Lo más útil es apoyar el #2786 con la prueba que piden: la misma salida antes y después, sobre un corpus amplio. Después habría que pasar a `tokenizers` 1.x. No se controla cuándo, ni si entra.
3. **Un Unigram compacto propio** (el enfoque B de la [exploración](exploration.md)). Es lo que más ahorra, unos 219 MiB, pero hay que copiar el Viterbi exacto y mantenerlo.

**Recomendación para cuando se retome:** la opción 1, siguiendo el #2786. Reutiliza el trabajo de otros, es el cambio más chico que pasa la puerta, y el fork se abandona cuando una versión 1.x con el double-array traiga lo mismo. La idea queda en [ideas.md](../../../ideas.md) con estos datos.

### Lo que no se midió

- **Linux:** por la razón que da **Decisión**. La línea de base del daemon en Linux es 284,6 MB (`verify.md:186`).
