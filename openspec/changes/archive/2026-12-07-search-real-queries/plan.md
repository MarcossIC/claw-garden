# search-real-queries — Plan

Corre en: local · Necesita a la persona: para autorizar la copia de prod y el costo del juez, y para calibrar al juez (30 pares)

## Problema

Tres cambios de la búsqueda quedaron cerrados sin código el 2026-11-22: memory-score-fusion (136), lexical-common-terms (137) y lexical-stemming (139). Se reabren si la búsqueda real no encuentra lo guardado (`openspec/ROADMAP.md`, «Cerrados sin código»). Las tres exploraciones midieron sólo sobre golden sintéticos (`docs/eval/golden-expanded.json`), y ninguna sabe cuánto ganaría cada una con las búsquedas que de verdad se hacen.

Hay búsquedas reales para medirlo. Los transcripts de Claude Code guardan 420 llamadas a `search_memory` (343 consultas distintas) entre el 2026-10-25 y el 2026-12-07, de 15 carpetas. La mediana es de 17 palabras, y 196 de las 343 pasan de 16. El canal léxico usa sólo las primeras 16 (`MAX_LEXICAL_TOKENS`, `crates/clawg-core/src/memory/retrieval/search.rs:623`).

## Objetivo y fuera de alcance

Medir, sin tocar el producto, cuánto podría ganar cada uno de los tres cambios con las búsquedas reales, en calidad y en velocidad. Cada uno sale con un veredicto: pasa a su puerta con código, o se descarta con la evidencia escrita en su exploración.

Fuera de alcance: cambiar el ranking, el esquema o el contrato MCP. Tampoco abrir ni escribir el perfil `prod`: se trabaja sobre una copia de un snapshot que ya existe. No se mide la parte de docs (`search_project`).

## Hecho

- H1. Cada consulta real tiene sus 10 primeros resultados de hoy, sacados del daemon real con el modelo real sobre la copia → `docs/eval/real-queries/base.jsonl`.
- H2. Cada consulta tiene los 10 primeros de cada canal simulado (abajo) → `docs/eval/real-queries/arms.jsonl`.
- H3. Cada par consulta–memoria del pool tiene una nota del juez de 0, 1 o 2 → `docs/eval/real-queries/qrels.jsonl`.
- H4. El juez coincide con la persona en al menos 24 de 30 pares, tomados al azar antes de mirar los resultados.
- H5. Cada cambio tiene su veredicto con la regla de abajo, escrito en `Verificación` y en la exploración archivada del cambio.
- No cambia ningún archivo fuera de `openspec/changes/search-real-queries/`, `docs/eval/real-queries/` (ignorado por git) y, al final, las tres exploraciones archivadas.
- No se afloja ni se borra ningún test existente.

## Medición

**La copia.** El snapshot `~/.clawg/backups/memory-2026-12-07T02-04-04.545Z-pre-migration.db`, que es el estado de prod al actualizar a 0.105.1, se copia a un home temporal (`CLAWG_TEST_HOME`) junto con `models/multilingual-e5-small`. Ahí corre el `clawg.exe` de pruebas de `target-test` con `--profile dev --port 0`. La migración se aplica en la copia. Prod no se abre.

**Los brazos.** Cada brazo da sus 10 primeros por consulta, con el mismo alcance de proyecto y los mismos estados que la búsqueda real:

| Brazo | Qué simula | Cómo |
|---|---|---|
| `base` | hoy | `POST /v1/search` con la consulta, el proyecto (`project_path` de la llamada o su `cwd`) y `limit` 10, sin corte relativo; se anota además lo que el corte de 0,35 deja ver |
| `bm25_16` | lo que 136 podría subir: candidatos que el canal ya trae y el puntaje deja abajo | FTS5 sobre `memory_fts` de la copia, con la expresión de hoy (OR de los primeros 16 tokens), por `bm25` |
| `bm25_raros` | 137: sólo los términos que están en menos del 10 % de las filas, de toda la consulta y no sólo de las primeras 16 | ídem, con el df leído de `fts5vocab` |
| `bm25_raiz` | 139: las raíces en español y en inglés de cada token, buscadas como prefijo | ídem, con `snowballstemmer` (paquete Python que hoy no está instalado) |

**El juez.** Para cada consulta, la unión de los cuatro brazos (unas 25 memorias) se muestra sin decir de qué brazo sale cada una y en orden al azar, con el texto de la memoria cortado a 1.500 caracteres. Las notas son: 2 si responde o es lo que la búsqueda buscaba, 1 si está relacionada pero no alcanza, 0 si no sirve. Lo hacen subagentes de Claude en lotes de unas 20 consultas. La persona califica 30 pares al azar sin ver la nota del juez, y si coinciden menos de 24 se corrige la consigna del juez y se repite.

**Las cifras.** Se fijan antes de mirar los resultados:

- Calidad de hoy: las consultas con al menos una nota 2 en lo que el agente ve, y el nDCG@10 de `base`.
- **Margen de cada cambio:** las consultas donde su brazo trae una memoria con nota 2 que `base` no tiene entre sus 10.
  - 136 usa `bm25_16`.
  - 137 usa `bm25_raros`, contando sólo lo que `bm25_16` no trae.
  - 139 usa `bm25_raiz`, contando sólo lo que `bm25_16` no trae.
- Velocidad (137): el tiempo del `MATCH` de hoy contra el de sólo los raros sobre la copia (unas 62.000 filas), con la mediana y el p95 de 5 corridas por consulta. Se compara con el `search.duration` del daemon sobre la misma copia.

**Regla de decisión, escrita antes de medir:**

| Cambio | Pasa a su puerta con código si | Si no |
|---|---|---|
| 136 | margen ≥ 10 consultas **y** ≥ 5 % de las juzgadas | se descarta |
| 137 | margen ≥ 10 consultas y ≥ 5 %, **o** el `MATCH` de sólo raros ahorra ≥ 20 % del p50 de una búsqueda completa | se descarta |
| 139 | margen ≥ 10 consultas y ≥ 5 % | se descarta, y la migración nunca se escribe |

El margen es una cota superior: dice que hay algo que ganar, no que el cambio lo gane sin romper otra cosa. Eso lo mide la puerta de cada cambio: `rag-eval --real --diff` con sus umbrales, más el mismo juez sobre las consultas reales cuyo resultado cambió, comparando A contra B a ciegas. Si los números empeoran y el juez dice que el resultado es más preciso, decide la persona mirando esos casos.

## Pasos

1. Extraer las llamadas de los transcripts → `docs/eval/real-queries/calls.jsonl` (hecho: `extract.py`).
2. Copiar el snapshot y el modelo a un home temporal, levantar el daemon de pruebas y correr `base`; guardar el `search.duration` del daemon.
3. Correr los brazos léxicos sobre la misma copia con `sqlite3`/Python.
4. Armar el pool y sacar los 30 pares de calibración; la persona los califica.
5. Juez por lotes → `qrels.jsonl`.
6. Calcular las cifras y los veredictos; escribirlos en `Verificación` y en cada exploración archivada.
7. Borrar el home temporal.

## Registro

- 2026-12-07: la persona eligió hacer este paso 0 antes de reabrir cualquiera de los tres («me gustaría darles la oportunidad ahora que el piloto ya está cerrado; en caso de no ganar nada los descartaría»).

- 2026-12-07: la persona aprobó el plan y la recomendación de búsqueda, y autorizó instalar `snowballstemmer`. Quedó en un entorno virtual en `docs/eval/real-queries/.venv` (ignorado), porque el Python del sistema rechaza instalaciones globales (PEP 668).
- 2026-12-07: decisiones tomadas sin preguntar, con la lectura más estrecha del plan:
  - El daemon es el `clawg.exe` que ya estaba en `target-test` (dice 0.105.1). Desde `de256467` (el bump a 0.105.1) sólo cambió el código de métricas (`git diff --stat de256467 HEAD -- crates/*/src`), así que la búsqueda es la de HEAD. No se compiló nada.
  - El alcance de cada consulta sale de `project_path`, después del `cwd` de la llamada y, si no hay ninguno de los dos, de la carpeta del transcript, comparados con `project_path.root_path` de la copia. Se resolvieron las 343: 285 por ruta, 38 por transcript y 20 con `all_projects`.
  - Lo que ve el agente es la búsqueda con el corte de 0,35, recortada al `limit` de la propia llamada (10 si no lo pasó).
  - Los brazos léxicos no aplican el predicado de lectura entre agentes, porque en la copia ningún agente oculta a otro. `bm25_raiz` usa las raíces de los primeros 16 tokens, como el canal de hoy, para no mezclar su efecto con el de 137. Una raíz de menos de 3 letras se busca entera, no como prefijo. El df de `bm25_raros` se lee del término normalizado como lo hace `unicode61 remove_diacritics 2`.
  - El juez corre con Sonnet, en 18 lotes de 20 consultas (`judge.md`, `batches/`). La calibración usa la semilla 20261207 y se sacó antes de que existiera ninguna nota.
  - Velocidad: el daemon de `target-test` es un build de debug. Su `search.duration` total queda entre 250 y 500 ms por búsqueda, y el canal léxico entre 50 y 75 ms (`/v1/metrics`, 686 búsquedas). El `MATCH` se cronometró con el SQLite de Python, que viene optimizado. Por eso el ahorro de 137 se compara contra el total de debug y contra el total que tendría que tener un build de release para que el ahorro llegara al 20 %. Correr un release sobre la copia necesita autorización.
- 2026-12-07: la persona pidió que los 30 pares de H4 los califique un subagente Fable con esfuerzo xhigh en lugar de ella («Lo hará mejor que yo»). Lo califica a ciegas, desde una copia de `calibracion.md` fuera de `docs/eval/real-queries/`, sin acceso a `qrels.jsonl`. Con eso, H4 mide el acuerdo entre dos modelos distintos (Sonnet como juez y Fable como calibrador), no entre el juez y una persona. La comparación la hace `calibrate.py`.
- 2026-12-07: la calibración dio 23 de 30. La regla pedía corregir el juez y repetirlo; la persona eligió aceptar los veredictos, porque las 7 diferencias son de un punto con el juez más estricto y un juez más generoso sólo agranda los márgenes. Corregir y repetir costaba otras 18 tandas de Sonnet sin poder cambiar ningún veredicto.
- 2026-12-07: el cambio no tenía número; al archivarlo toma el 157.

## Verificación

Medido el 2026-12-07 sobre la copia del snapshot `pre-migration`, con el modelo real. Los archivos están en `docs/eval/real-queries/` (ignorado por git): `base.jsonl`, `arms.jsonl`, `pool.jsonl`, `qrels.jsonl`, `timing.jsonl` y `score.json`, calculado con `TOTAL_P50_MS=444 python score.py .`. El home temporal se borró al terminar.

**H4: 23 de 30, uno menos que el umbral.** Calificó Fable con esfuerzo xhigh, a ciegas (ver Registro); la comparación es `python calibrate.py . calibracion-fable.md`. Las 7 diferencias son de un solo punto, y en las 7 el juez dio la nota más baja: 2 contra 1 en tres pares, 1 contra 0 en cuatro. Ningún par tiene un 0 de uno y un 2 del otro. Eso no puede cambiar un veredicto: el margen cuenta las memorias con nota 2 que `base` no trae, así que un juez más generoso sólo lo agranda. Lo que sí queda bajo es la calidad de hoy, que se lee como una cota inferior. La persona eligió aceptar los veredictos con esa lectura en lugar de corregir el juez y repetirlo.

| Hecho | Resultado |
|---|---|
| H1 | 343 consultas con sus 10 primeros y lo que deja ver el corte de 0,35 → `base.jsonl` |
| H2 | 343 consultas con los 10 primeros de cada brazo; ningún brazo quedó vacío → `arms.jsonl` |
| H3 | 7.699 pares, todos con nota (0: 3.643, 1: 2.583, 2: 1.473), ninguno fuera del pool y ninguno repetido → `qrels.jsonl` |
| H4 | no se cumple: 23 de 30 contra Fable, todas las diferencias de un punto y con el juez más estricto; aceptado por la persona (arriba) |
| H5 | los tres veredictos abajo, y en las tres exploraciones archivadas |

**Calidad de hoy** (cota inferior, por H4). En 303 de las 343 consultas, lo que ve el agente trae al menos una memoria con nota 2. Contando los 10 primeros, son 307. El nDCG@10 medio de `base` es 0,604, sobre 342 consultas: una no tiene ninguna nota mayor que 0 en su pool.

**Margen de cada cambio, con la regla fijada antes de medir:**

| Cambio | Margen | Regla | Veredicto |
|---|---|---|---|
| 136 (`bm25_16`) | 212 consultas (61,8 %) | ≥ 10 y ≥ 5 % | pasa a su puerta |
| 137 (`bm25_raros`, sin lo de `bm25_16`) | 84 (24,5 %) | ≥ 10 y ≥ 5 % | pasa a su puerta |
| 139 (`bm25_raiz`, sin lo de `bm25_16`) | 88 (25,7 %) | ≥ 10 y ≥ 5 % | pasa a su puerta |

**Velocidad de 137.** El `MATCH` de hoy tarda una mediana de 44,1 ms (p95 61,5) y el de sólo los raros 18,2 ms (p95 31,3). Leer el df cuesta una mediana de 1,4 ms (p95 2,0). El ahorro neto queda en 24,0 ms de mediana y 41,3 ms de p95. El daemon de debug tarda unos 444 ms por búsqueda completa (media de `search.duration`; la mediana cae entre 250 y 500 ms), así que ahí el ahorro es el 5,4 %, por debajo del 20 %. Para llegar al 20 %, una búsqueda en release tendría que tardar 120 ms o menos. No se midió, y no cambia el veredicto, porque 137 ya pasa por calidad.

**Lectura de las cifras, fuera de la regla.** El margen cuenta cualquier memoria con nota 2 que `base` no tenga, y hoy `base` ya trae una media de 2,3 por consulta. Por eso el margen de 136 es tan alto: en 212 consultas `bm25_16` suma otra memoria útil, que a veces es la segunda o la tercera. Lo que más importa son las 36 consultas donde los 10 primeros de `base` no traen ninguna memoria con nota 2:

- `bm25_16` encuentra una en 14 de esas 36.
- `bm25_raros` encuentra una en 15. Sólo 2 de ellas no las encuentra `bm25_16` (las consultas 186 y 258).
- `bm25_raiz` encuentra una en 19. Sólo 5 de ellas no las encuentra `bm25_16` (31, 59, 143, 258 y 300).

Es decir: lo que más rescata es dejar que suban los candidatos que el canal léxico ya trae (136). Lo que 137 y 139 agregan por encima de eso, en las consultas que hoy fallan, son pocos casos. Esto no cambia los veredictos, pero dice qué puerta conviene abrir primero y qué esperar de las otras dos.
