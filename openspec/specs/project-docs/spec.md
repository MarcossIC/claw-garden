# project-docs — Especificación

Fuente de verdad del comportamiento actual del índice de la documentación y el código de un proyecto: de qué raíces lee el daemon los archivos, qué archivos entran, cómo se trocean, cómo se mantiene el índice al día, cómo se busca (`POST /v1/projects/docs/search`), cómo el usuario agrega una raíz (`clawg projects add`) y la herramienta `search_project` que lo expone al agente. La identidad del proyecto, su raíz registrada y la marca `index_docs` que guarda el registro están en [`specs/project`](../project/spec.md); la búsqueda de memorias, el ranking y `recall_context`, en [`specs/retrieval`](../retrieval/spec.md) (indexar no los cambia: último apartado); el enmascarado de secretos, en [`specs/secrets`](../secrets/spec.md); las herramientas del puente en general, en [`specs/mcp`](../mcp/spec.md); la medición con `rag-eval --docs`, en [`specs/eval`](../eval/spec.md).

**Origen:**
- [project-indexing](../../changes/archive/2026-10-15-project-indexing/proposal.md), archivado el 2026-10-15.
- [project-root-guard](../../changes/archive/2026-10-15-project-root-guard/proposal.md), archivado el 2026-10-15 (qué raíces se leen, el 403 de la búsqueda, `clawg projects add` y la columna `index_docs`).
- [untrusted-recall](../../changes/archive/2026-10-20-untrusted-recall/proposal.md), archivado el 2026-10-20 (la raíz del puente se acepta sola sólo si es un proyecto, y la frase del 403).
- [docs-refresh-background](../../changes/archive/2026-10-22-docs-refresh-background/proposal.md), archivado el 2026-10-22 (el refresco vencido corre en segundo plano y la búsqueda lo espera a lo sumo 3 s, el error del último refresco en `warning`, y un doc con un vector inservible no frena a los demás).
- [piece-boundaries](../../changes/archive/2026-10-24-piece-boundaries/proposal.md), archivado el 2026-10-24 (PB3: un pasaje largo se corta en frontera de palabra). El divisor y su regla están en [`specs/pieces`](../pieces/spec.md) (PB1).
- [ram-footprint](../../changes/archive/2026-10-24-ram-footprint/proposal.md), archivado el 2026-10-24 (RF1: sólo un registro que trae `index_docs: true` lanza el refresco de fondo, no uno que encuentra la raíz ya aceptada, como los de los hooks).
- [ram-footprint-gates](../../changes/archive/2026-10-29-ram-footprint-gates/proposal.md), archivado el 2026-10-29, que sale en 0.67.0 (RM5: el refresco reutiliza el vector de cada pasaje cuyo texto indexado no cambió, en «Refresco incremental» y «RM5»). La vista de sólo lectura del ONNX y la carga que no se pisa con la reparación están en [`specs/storage`](../storage/spec.md) (RM1 y RM2).
- [docs-index-cost](../../changes/archive/2026-10-31-docs-index-cost/proposal.md), archivado el 2026-10-31, que sale en 0.69.0 (IC1 e IC2: el refresco mide el tiempo de cada fase por doc y el daemon lo escribe en una línea del log, en «Refresco incremental»). La medición del índice con `rag-eval --docs` está en [`specs/eval`](../eval/spec.md) (IC3 a IC8).
- [docs-search-quality](../../changes/archive/2026-10-31-docs-search-quality/proposal.md), archivado el 2026-10-31, que sale en 0.71.0 (en «Refresco incremental», las rutas que el refresco deja fuera y el troceo que comparte con el eval; en «Límites conocidos», la calidad medida y las alternativas del canal léxico y del prefijo que no pasaron su puerta). Lo que mide, DQ1 a DQ5, está en [`specs/eval`](../eval/spec.md).
- [docs-index-speed](../../changes/archive/2026-11-01-docs-index-speed/proposal.md), archivado el 2026-11-01, que sale en 0.73.0 (IS1, IS2 e IS7 a IS14: el refresco embebe del pasaje más largo al más corto y los docs comparten las llamadas al embedder a través de una cola acotada, en «Refresco incremental» y «La cola del refresco»). El relleno que mide `rag-eval --docs` (IS3 e IS15) está en [`specs/eval`](../eval/spec.md), IC6, y el caso de `e5_golden` que fija el orden (IS4), en [`specs/storage`](../storage/spec.md).
- [bridge-project-identity](../../changes/archive/2026-11-07-bridge-project-identity/proposal.md), archivado el 2026-11-07, que salió en 0.78.0 (se acepta sola una carpeta que el cliente MCP tiene abierta, y no sólo la raíz del puente, en «Qué raíces se leen», «El puente acepta su raíz sola sólo si es un proyecto» y la herramienta `search_project`; la frase del 403). Las carpetas abiertas están en [`specs/mcp`](../mcp/spec.md), BI3 y BI9.
- [retire-legacy-kinds](../../changes/archive/2026-11-07-retire-legacy-kinds/proposal.md), archivado el 2026-11-07, que sale en 0.79.0 (sólo lo que decía de las tablas que V32 retira; no hay requisito nuevo).
- [docs-index-status](../../changes/archive/2026-11-12-docs-index-status/proposal.md), archivado el 2026-11-12, que sale en 0.83.0 (ST1, ST2, ST4 y ST6: el índice guarda en memoria el refresco que corre y el último que terminó, contados en archivos, y el daemon escribe una línea de log cuando el refresco conoce su plan, en «Refresco incremental», después de «IC2. La línea del daemon»). Lo que `/health` y `clawg status` muestran de ese estado está en [`specs/daemon-access`](../daemon-access/spec.md), ST3 y ST5. Son IS1 a IS6 en la spec de ese cambio y ST1 a ST6 acá, para no chocar con los ids de docs-index-speed, que ya usa IS en esta spec.
- [docs-index-footprint](../../changes/archive/2026-12-06-docs-index-footprint/plan.md), archivado el 2026-12-06, que sale en 0.105.0 (el índice léxico sin copia del texto, V33, y los bloques de 128 vectores, V34, en la definición del índice y en «Datos de la versión anterior»). Cómo se compactan bloques de cualquier tamaño está en [`specs/storage`](../storage/spec.md), SC1 y SC2.

## Definiciones

- **Raíz:** la `root_path` que `POST /v1/projects` guardó en `project` para un id de raíz ([`specs/project`](../project/spec.md), R4 y R15). El índice de docs, `index_docs` y su refresco son de la raíz, no del proyecto: dos clones de un remoto comparten las memorias y cada uno tiene el índice de su checkout, porque sus ramas pueden tener otros archivos ([`specs/project`](../project/spec.md), R16). `search_project` busca con el id de raíz que el registro responde (`root_id`).
- **Raíz del puente:** la raíz que el puente resolvió de su cwd al arrancar (`default_project`, `crates/clawg-cli/src/mcp/server.rs:470-472`). Sin `.git` en ningún antecesor, es el cwd mismo (`resolve_project_root`, `crates/clawg-core/src/memory/projects/identity.rs:41-53`), así que puede ser el directorio del usuario o cualquier carpeta en la que se abrió el cliente.
- **Proyecto, para el puente:** una raíz con un `.git` (carpeta, o el archivo de un worktree) o con uno de los manifiestos que el corpus lee (`Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`) en ella misma (`has_project_marker`, `crates/clawg-core/src/memory/project_docs/corpus.rs:32`).
- **Raíz aceptada:** una fila de `project` con `index_docs = 1`: el daemon puede leer sus archivos.
- **Raíz sólo registrada:** una fila de `project` con `index_docs = 0`: sus memorias se re-keyean y se buscan como las de cualquier proyecto, pero el daemon no lee sus archivos.
- **Ruta relativa:** la ruta de un archivo respecto de la raíz, con `/` como separador en todas las plataformas.
- **Doc:** archivo de la raíz que el corpus acepta: un Markdown, un manifiesto o un archivo de código. El nombre alcanza a los tres.
- **Sección:** un encabezado ATX de Markdown y las líneas que le siguen hasta el próximo encabezado de cualquier nivel, o el texto anterior al primer encabezado (preámbulo).
- **Breadcrumb:** la ruta relativa seguida de los encabezados (o, en código, las cabeceras de definición) que contienen al pedazo, del más externo al propio, unidos con ` > `. El del preámbulo y el de un manifiesto es sólo la ruta relativa.
- **Pasaje:** una fila de `project_doc_chunk`: el breadcrumb, el texto de un pedazo de un doc, su vector y su entrada léxica.
- **Texto indexado:** `breadcrumb + "\n\n" + cuerpo` (`Passage::indexed_text`, `crates/clawg-core/src/memory/project_docs/chunk.rs:28`). Es lo que se embebe y lo que entra al índice léxico.
- **Huella de un doc:** el sha256 de sus bytes en el disco y el id del modelo que embebió sus pasajes (`Fingerprint`, `crates/clawg-core/src/memory/project_docs/mod.rs:173`).
- **Refresco:** la pasada que deja el índice de un proyecto igual a sus docs en el disco (`refresh`, `mod.rs:488`).

El índice vive en cuatro tablas propias (`project_doc_file`, `project_doc_chunk`, `project_doc_vectors`, `project_doc_fts`; `crates/clawg-core/migrations/V12__project_docs.sql`). `project_doc_vectors` es un `vec0` de 384 dimensiones con `project_id` como partition key, así que el filtro por proyecto se aplica dentro del KNN, en bloques de 128 vectores (`chunk_size`, `crates/clawg-core/migrations/V34__docs_vector_chunk_size.sql`): sqlite-vec reserva cada bloque entero al crearlo, y con el tamaño por defecto de 1.024 una raíz de un solo archivo ocupaba 1,5 MB. `project_doc_fts` es un FTS5 sin contenido (`content=''`, `crates/clawg-core/migrations/V33__docs_text_index_without_content.sql`): guarda los tokens del texto indexado, los tamaños que lee BM25 y, con `contentless_unindexed`, el `project_id` que filtra la búsqueda, pero no el texto, que sale de `project_doc_chunk`. Con `contentless_delete` acepta el borrado por `rowid` que hacen un reindexado y la purga. Ninguna sentencia del índice nombra una tabla de memorias, y no hay access tracker, tiers ni decaimiento: un doc no "se usa", está en el disco.

## Qué raíces se leen

El daemon MUST leer los archivos sólo de una raíz aceptada. Una raíz queda aceptada cuando la registra un puente que la tiene como carpeta abierta (una raíz que declara el cliente MCP o, sin raíces, el directorio donde arrancó el puente: [`specs/mcp`](../mcp/spec.md), BI3) y es un proyecto que se indexa solo ([abajo](#el-puente-acepta-su-raíz-sola-sólo-si-es-un-proyecto)), o cuando el usuario la agrega con `clawg projects add` (más abajo). Cualquier otra raíz, una carpeta abierta que no es un proyecto o una que el modelo nombre en `project_path` sin tenerla abierta, queda sólo registrada. La marca se guarda en `project.index_docs` y sólo sube ([`specs/project`](../project/spec.md), R4 y R6).

La guarda está junto a la lectura, no en quien la pide. `root_of` (`crates/clawg-core/src/memory/project_docs/mod.rs:890`) lee `root_path` e `index_docs`. Con una raíz sólo registrada MUST devolver `DocIndexError::NotAccepted` (`mod.rs:52`), un error distinto de `UnknownProject`. Todo refresco pasa por `RefreshGuard::run`, que pide la raíz a `root_of` antes de recorrer nada (`mod.rs:252`). Así ningún camino lee el disco de una raíz sólo registrada, aunque quien llame no mire la marca.

#### Escenario: registrada sin indexar
- GIVEN una raíz con un `README.md`
- WHEN se registra sin `index_docs` (o con `false`)
- THEN `project` tiene su fila con `index_docs = 0` y, una vez cargado el embedder, `project_doc_file` no tiene filas de ella

#### Escenario: el refresco se niega
- GIVEN una raíz sólo registrada
- WHEN se llama a `try_refresh` sobre ella
- THEN falla con `NotAccepted` y el índice no tiene ninguna fila

**Tests:** `a_root_registered_without_its_docs_is_not_indexed` en `crates/clawg-cli/tests/api.rs`; `a_root_that_was_not_accepted_is_not_read` en `crates/clawg-core/src/memory/project_docs/mod.rs`.

## El puente acepta su raíz sola sólo si es un proyecto

El puente MUST pedir `index_docs` para una carpeta abierta, una raíz del cliente o su propio directorio, sólo cuando `auto_indexable` la acepta (`corpus.rs:26`): la raíz es un proyecto (tiene un `.git` o un manifiesto), no es el directorio del usuario y tiene padre, así que no es una raíz del sistema de archivos (`/`, `C:\`). El directorio del usuario y una raíz del sistema guardan paquetes de terceros y notas privadas aunque lleven un `.git`, y una carpeta sin marcador no es un proyecto. `auto_indexable(root, home, has_marker)` es pura y compara `home` tal como llega; `has_project_marker` (`corpus.rs:32`) es lo único que mira el disco.

El puente lo decide en cada llamada, sobre sus carpetas abiertas (`indexable_folders`, `crates/clawg-cli/src/mcp/server.rs`), con el directorio del usuario canonicalizado como su raíz (`canonical_home`: `canonicalize` y `strip_verbatim`), para que un enlace simbólico o el prefijo `\\?\` de Windows no lo esquiven. A `indexes_docs` ([`specs/project`](../project/spec.md), R6) le pasa las que se aceptan: una carpeta abierta que no es un proyecto se registra sin `index_docs`, como una ajena. `clawg projects add` la sigue aceptando, y `POST /v1/projects` no cambia: un cliente con el token puede pedir `index_docs` por cualquier raíz ([«Límites conocidos»](#límites-conocidos)).

Una raíz ya aceptada lo sigue estando: el registro sólo sube la marca ([`specs/project`](../project/spec.md), R4), y no distingue una marca del puente de una de `clawg projects add`. Así, una carpeta que un puente de una versión anterior aceptó sola sigue indexada hasta editar la base a mano.

#### Escenario: una carpeta sin marcador
- GIVEN un puente `dev` iniciado en una carpeta con un `README.md` y sin `.git` ni manifiesto
- WHEN guarda una memoria y busca en el proyecto sin `project_path`
- THEN el save funciona, la raíz queda con `index_docs = 0` y sin docs en el índice, y `search_project` es un error con la frase del 403 ([«Búsqueda»](#búsqueda)) y ``clawg projects add "<raíz>" --profile dev``

#### Escenario: la tabla de `auto_indexable`
- el directorio del usuario, aun con `.git`: no; `/`: no; una carpeta sin marcador: no; un proyecto bajo el directorio del usuario: sí; un proyecto sin directorio del usuario con que comparar: sí

#### Escenario: los marcadores
- GIVEN una carpeta vacía, después con un `README.md`, después con un `Cargo.toml`, y otra con un archivo `.git` como el de un worktree
- THEN es proyecto con el `Cargo.toml` y con el archivo `.git`, no antes

**Tests:** `auto_indexable_wants_a_project_that_is_not_home` y `a_git_or_a_manifest_marks_a_project` en `crates/clawg-core/src/memory/project_docs/corpus.rs`; `a_bridge_in_a_folder_that_is_not_a_project_indexes_nothing` en `crates/clawg-cli/src/mcp/server.rs`. `only_an_open_folder_is_indexed` (`crates/clawg-cli/src/mcp/tools.rs`) fija que `indexes_docs` compara con las carpetas que recibe, y `a_root_the_client_declares_is_indexed_like_the_directory` (`server.rs`), que una raíz del cliente se acepta como el directorio del puente.

## Corpus

La decisión de qué archivo es un doc MUST ser una función pura de la ruta relativa (`classify`, `crates/clawg-core/src/memory/project_docs/corpus.rs:45`):

- es **manifiesto** si su nombre es exactamente `Cargo.toml`, `package.json`, `pyproject.toml` o `go.mod`;
- es **Markdown** si su extensión es `md`, `mdx` o `markdown`, sin distinguir mayúsculas;
- es **código** si su extensión es `rs`, `py`, `ts` o `tsx`, sin distinguir mayúsculas (`CodeLang::from_extension`, `crates/clawg-core/src/memory/project_docs/code.rs:42`);
- cualquier otro archivo MUST NOT entrar.

El recorrido del disco (`walk`, `corpus.rs:84`), aparte de esa función:

- MUST respetar `.gitignore`, `.ignore` y `.git/info/exclude`, también en una raíz sin `.git`;
- MUST NOT entrar a `.git` ni seguir enlaces simbólicos;
- MUST incluir los directorios ocultos que no estén ignorados (`.claude/`, `.github/`);
- MUST NOT considerar un `.gitignore` por encima de la raíz ni el ignore global de git;
- MUST saltear un archivo de más de 256 KiB (`MAX_DOC_BYTES`, `corpus.rs:14`) o que no sea UTF-8 válido, y contarlo como salteado. El tamaño se descarta al recorrer; el UTF-8, al leer el doc en el refresco, que suma ese archivo a los salteados del reporte;
- MUST tomar a lo sumo 2.000 docs por proyecto (`MAX_DOCS`, `corpus.rs:17`), en orden de ruta relativa (orden de bytes de la cadena), y contar el resto como salteados. Se ordena al final y no por el orden del recorrido, para que el tope elija los mismos docs en cada corrida y en cada plataforma;
- MUST devolver un error si la raíz no existe o no es un directorio (`CorpusError::NotADirectory`).

#### Escenario: qué entra
- GIVEN una raíz con `README.md`, `docs/guia.MD`, `.claude/CLAUDE.md`, `crates/a/Cargo.toml`, `src/main.rs`, `target/x.md` con `target/` en `.gitignore`, y `.git/HEAD`
- WHEN se recorre
- THEN los docs son `.claude/CLAUDE.md`, `README.md`, `crates/a/Cargo.toml`, `docs/guia.MD` y `src/main.rs`, en ese orden

#### Escenario: topes
- GIVEN un Markdown de 300 KiB y otro con bytes que no son UTF-8
- WHEN se recorre
- THEN el grande no es doc y cuenta como salteado; el otro se descarta al leerlo y también cuenta como salteado

**Tests:** `classify_takes_markdown_in_any_case`, `classify_takes_manifests_by_exact_name`, `classify_takes_code_by_extension` y `classify_leaves_out_everything_else` (puros), `the_walk_honours_gitignore_and_keeps_hidden_docs`, `oversized_and_binary_files_are_skipped` y `a_root_that_is_not_a_directory_is_an_error` (con directorios temporales) en `crates/clawg-core/src/memory/project_docs/corpus.rs`.

## Troceo de Markdown

`chunk_markdown(ruta, texto, splitter)` (`crates/clawg-core/src/memory/project_docs/chunk.rs:41`) MUST ser pura y:

- reconocer como encabezado una línea con hasta 3 espacios, de 1 a 6 `#` y un espacio o el fin de línea; el texto del encabezado MUST quedar sin los `#` de apertura ni de cierre;
- MUST NOT reconocer un encabezado dentro de un bloque de código cercado (```` ``` ```` o `~~~`, que cierra con el mismo carácter y al menos el mismo largo);
- dar un pasaje por sección con texto no vacío; una sección sin cuerpo MUST NOT dar pasaje, pero su encabezado MUST seguir en el breadcrumb de sus subsecciones;
- formar el breadcrumb con los encabezados de nivel estrictamente menor que la contienen, más el propio;
- recortar un breadcrumb de más de 256 bytes (`MAX_BREADCRUMB_BYTES`, `chunk.rs:12`) por el principio, en un límite de carácter, con `…` adelante, para conservar los encabezados más cercanos;
- si el texto indexado pasa de `CHUNK_MAX_TOKENS` (480, `crates/clawg-core/src/memory/embedding/chunker/mod.rs:26`), partir el cuerpo con el `TokenSplitter` en pedazos que, con el breadcrumb, entren en el tope, con `CHUNK_OVERLAP_TOKENS` (64, `chunker/mod.rs:32`) de solapamiento y los bordes en frontera de palabra (PB3), y repetir el breadcrumb en cada pedazo (`emit`, `chunk.rs:127`).

Sólo se reconocen los encabezados ATX: los de subrayado (`===` o `---` bajo una línea) son texto, porque `---` también es una regla horizontal o el cierre de un front matter. Un encabezado con cuatro espacios de sangría es texto.

El `TokenSplitter` usa el tokenizer de la ingesta si ya cargó; si no, cuenta por bytes (`TokenSplitter::fallback`), como el chunker de los saves.

#### Escenario: secciones y breadcrumb
- GIVEN `docs/guia.md` con `intro`, `# Guía`, `texto A`, `## Instalación`, `### macOS`, `texto B`, `## Uso`, `texto C`
- WHEN se trocea
- THEN los pasajes son `docs/guia.md` / `intro`, `docs/guia.md > Guía` / `texto A`, `docs/guia.md > Guía > Instalación > macOS` / `texto B` y `docs/guia.md > Guía > Uso` / `texto C`

#### Escenario: código cercado
- GIVEN una sección con un bloque ```` ```sh ```` que contiene `# no es encabezado`
- WHEN se trocea
- THEN la sección da un solo pasaje que incluye esa línea

#### Escenario: sección larga
- GIVEN una sección de 1.600 palabras
- WHEN se trocea
- THEN da varios pasajes, cada uno con el breadcrumb de la sección, ninguno de más de 480 tokens, y el final de cada uno se repite al principio del siguiente

**Tests:** en `crates/clawg-core/src/memory/project_docs/chunk.rs`: `sections_carry_their_breadcrumb`, `a_heading_inside_a_fence_does_not_split`, `a_fence_closes_only_with_its_own_character_and_length`, `an_empty_section_gives_no_passage_but_names_its_children`, `closing_hashes_are_not_part_of_the_heading`, `a_heading_indented_four_spaces_is_text`, `a_long_section_is_split_with_overlap_under_the_cap`, `a_long_breadcrumb_keeps_its_nearest_headings` y `an_empty_doc_has_no_passages`.

## Troceo de manifiestos

Un manifiesto MUST dar un único pasaje con breadcrumb igual a su ruta relativa y su texto completo como cuerpo, partido como el de Markdown si no entra en el tope (`chunk_manifest`, `chunk.rs:80`). Uno sin texto que no sea blanco MUST NOT dar pasaje.

**Tests:** `a_manifest_is_one_passage_named_by_its_path` y `an_empty_doc_has_no_passages` en `chunk.rs`.

## Troceo de código

Un archivo de código MUST trocearse con `chunk_code(ruta, texto, lenguaje, splitter)` (`crates/clawg-core/src/memory/project_docs/code.rs:63`), pura, con un parser de tree-sitter por lenguaje (Rust, Python, TypeScript y TSX; uno por llamada, así que no hay estado compartido). El método es de arriba abajo y junta los hermanos chicos hasta el tope, de modo que una definición se corta sólo si ella sola no entra:

- el tamaño de un nodo MUST medirse en caracteres que no son espacio en blanco (`non_whitespace_len`), para que el tope no dependa del formateo; el tope es `CODE_CHUNK_MAX_CHARS` (1.200, `code.rs:13`);
- los hijos de la raíz MUST recorrerse en orden: un nodo que entra en el tope se suma al pedazo en curso si el total sigue dentro, o abre un pedazo nuevo; un nodo que no entra cierra el pedazo en curso y se trocea por sus propios hijos con la misma regla (`split`, `code.rs:142`); una hoja que no entra va sola en su pedazo;
- el texto de un pedazo MUST ser el rango del archivo desde el principio de su primer nodo hasta el final del último, con los comentarios y las líneas en blanco entre ellos, así un doc comment (`///`, `#`, `/** */`) queda con la definición que documenta;
- el breadcrumb MUST ser la ruta seguida, con ` > `, de la cabecera de cada contenedor en el que se bajó: su primera línea sin el cuerpo (lo que viene desde `{`, o sin el `:` final de Python), recortada a 120 bytes (`MAX_LABEL_BYTES`), por ejemplo `crates/a/src/lib.rs > impl DocIndex`. Un nodo que es el cuerpo de su contenedor (`block`, `declaration_list`, `class_body`…) no suma etiqueta, ni uno que empieza en la misma línea que la última etiqueta (`export` y `class` comparten una). Si un pedazo junta nodos de distintas etiquetas, lleva las de su nodo más grande. El breadcrumb pasa por el mismo recorte de 256 bytes que el de Markdown;
- cada pedazo MUST pasar además por el tope de tokens de Markdown (480 con el breadcrumb), partido con solapamiento si no entra, así una hoja larga no se trunca en silencio al embeber;
- si el parser no devuelve árbol, el archivo entero MUST partirse con el `TokenSplitter` bajo su ruta; un árbol con nodos de error se trocea igual;
- un archivo sin texto que no sea blanco MUST NOT dar pasajes, y un pedazo sin ningún carácter alfanumérico (por ejemplo, sólo `}`) tampoco.

No se suman los imports al breadcrumb: alargan cada pasaje y el agente los tiene a un `read` de distancia. Todo lo demás (huella, refresco, secretos, búsqueda, `search_project`) es igual para el código que para los docs.

#### Escenario: funciones chicas juntas, un impl grande partido
- GIVEN un `lib.rs` con un `use`, una función de 3 líneas con su `///`, y un `impl Store` cuyo cuerpo pasa el tope y tiene dos métodos
- WHEN se trocea
- THEN el `use`, el doc comment y la función salen en un mismo pasaje con breadcrumb `lib.rs`, y cada método sale bajo `lib.rs > impl Store`, sin cortar ninguno por la mitad

#### Escenario: Python y TypeScript
- GIVEN una clase de Python y una de TypeScript que pasan el tope, con dos métodos cada una
- WHEN se trocean
- THEN sus métodos salen bajo `<ruta> > class <Nombre>` (`<ruta> > export class <Nombre>` en TypeScript con `export`)

**Tests:** en `crates/clawg-core/src/memory/project_docs/code.rs`: `non_whitespace_size_ignores_formatting`, `small_siblings_merge_and_keep_their_doc_comments`, `a_node_over_the_cap_is_split_by_its_children_under_its_header`, `python_and_typescript_classes_split_by_method`, `a_leaf_over_the_cap_falls_back_to_the_token_splitter`, `every_passage_fits_the_token_cap` y `an_empty_file_has_no_passages`; `classify_takes_code_by_extension` en `corpus.rs`; `a_refresh_indexes_code_by_definition` en `project_docs/mod.rs`.

## PB3. Un pasaje largo se corta en frontera de palabra

Los tres troceos parten un cuerpo largo por `emit` (`chunk.rs:127`), que lo corta con el mismo `TokenSplitter` que los saves: el de Markdown, el de manifiestos y el de código, también el archivo entero de uno sin árbol. Con un tokenizer cargado, sus pasajes MUST cortar con los bordes de [`specs/pieces`](../pieces/spec.md) PB1: ninguno empieza ni termina dentro de una palabra salvo una palabra más larga que el tope o un texto sin espacios, y el siguiente empieza en la frontera más cercana a los 64 tokens de solape. Sin tokenizer, el respaldo por bytes corta como antes.

Un pasaje ya guardado MUST NOT volver a partirse mientras su archivo no cambie de sha256 ni cambie el modelo (el refresco incremental de abajo): el índice existente toma los bordes nuevos a medida que sus archivos cambian.

#### Escenario: una sección de docs larga
- GIVEN una sección de Markdown de 1.600 palabras de varios subtokens (el `subword_tokenizer` de PB1)
- WHEN se trocea
- THEN ningún pasaje empieza ni termina dentro de una palabra, y cada uno, con su breadcrumb, entra en 480 tokens

**Test:** `a_long_section_is_not_cut_inside_a_word` (`crates/clawg-core/src/memory/project_docs/chunk.rs`).

## Refresco incremental

Un `refresh` (`crates/clawg-core/src/memory/project_docs/mod.rs:488`) que termina bien MUST dejar en el índice del proyecto exactamente los docs del disco, salvo los que no pudo releer o anotó en `RefreshReport::failed`, que quedan como estaban. Si el embedder falla o un vector no sirve, los docs afectados MUST quedar como estaban, como dicen los puntos de abajo. Además:

- un doc cuya huella coincide con la guardada MUST NOT re-leerse en pasajes ni re-embeberse;
- un doc nuevo o cambiado (otro sha256, u otro modelo) MUST reemplazar todos sus pasajes, vectores y entradas léxicas en **una** transacción por doc (`replace_doc`, `mod.rs:935`), así una búsqueda nunca ve medio doc. El embedding de los pasajes sin vector reutilizable (RM5) se hace antes de pedir la conexión, para no bloquear los saves mientras tanto, y en una llamada que el doc comparte con otros ([«La cola del refresco»](#la-cola-del-refresco));
- un doc que ya no está en el corpus MUST perder todos sus pasajes y su huella (`remove_docs`, `mod.rs:970`);
- un doc vacío o sin secciones con texto MUST guardar su huella sin pasajes;
- si la raíz no existe o no es un directorio, MUST NOT borrar nada y MUST devolver el error: el recorrido falla antes de leer las huellas guardadas, así que un disco "vacío" por error no arma un plan que borre todo;
- si el embedder falla en una llamada (`DocIndexError::Embed`) o devuelve otra cantidad de vectores que de textos (`DocIndexError::VectorCount`), los docs de esa llamada MUST quedar como estaban, el refresco MUST terminar con el error y el siguiente MUST reintentarlos: la huella vieja no coincide con el disco. Los docs de las llamadas anteriores ya están escritos y no se vuelven a embeber;
- si un vector de un doc no sirve (`to_unit` lo rechaza por su dimensión, un valor no finito o norma cero; `DocIndexError::Vector`), ese doc MUST quedar como estaba y anotarse en `RefreshReport::failed` con su ruta y la causa, y el refresco MUST seguir con los demás docs de su llamada y del plan, y con `remove_docs`. El siguiente MUST reintentarlo. El daemon MUST dejar cada doc salteado en el log como `warn`, y `rag-eval --docs` (`EvalDocIndex::index`, `crates/clawg-core/src/eval_api.rs:1508`) MUST fallar nombrándolo, porque una medición sin un doc mide otro corpus;
- MUST tomar los docs del recorrido salvo las rutas relativas que recibe para dejar fuera, que no lee (`scan`, `mod.rs:468`): un doc dejado fuera no se indexa ni cuenta en `RefreshReport::docs`. El daemon le pasa un conjunto vacío; sólo `rag-eval --docs` deja fuera los docs que citan una pregunta de su golden (DQ1 de [`specs/eval`](../eval/spec.md));
- MUST partir cada doc con `passages` (`mod.rs:373`), la misma función con la que `rag-eval --docs` comprueba los headings de su golden sin embeber (DQ2 de [`specs/eval`](../eval/spec.md)), así que el eval ve los breadcrumbs que indexa el refresco;
- MUST NOT leer ni escribir `memory`, sus vectores, su FTS ni el access tracker;
- MUST devolver cuántos docs vio, reindexó, dejó igual, quitó y salteó, cuántos pasajes escribió y qué docs dejó como estaban por un vector inservible (`RefreshReport`).

La huella se toma de los bytes que se leyeron para trocear, sin enmascarar, así un cambio en un secreto también reindexa. La decisión de qué hacer con cada doc MUST ser una función pura de las huellas del disco y las guardadas (`plan_refresh`, `mod.rs:190`). El `model_id` de cada doc es el del embedder: un cambio de modelo, o del pooling que su id nombra ([`specs/storage`](../storage/spec.md), «Pooling mean y re-embebido al arrancar»), reindexa todo sin código extra.

Sólo MUST correr un refresco por proyecto a la vez: un pedido de refresco mientras otro corre MUST volver enseguida diciendo que ya hay uno en curso, sin esperar (`DocIndex::begin`, `begin_if_due` y `try_refresh`, `mod.rs:278`, `:292` y `:347`). La marca se suelta también si el refresco falla o su tarea se cancela.

`DocIndex` MUST guardar, por proyecto, el error del último refresco que terminó, lanzado por una búsqueda o por un registro (`RefreshGuard::run`, `mod.rs:252`; `last_error`, `mod.rs:334`), escrito antes de soltar la marca, y MUST borrarlo cuando un refresco termina bien. Un refresco que no corrió porque había otro en curso, o que se canceló, MUST NOT cambiarlo. La raíz y su `index_docs` se leen de `project` en cada refresco (`root_of`, arriba). Si un nuevo registro cambia la raíz, el próximo refresco usa la nueva. Una raíz sólo registrada no se refresca: el refresco falla con `NotAccepted` antes de recorrer el disco.

#### Escenario: nada cambió
- GIVEN un proyecto ya indexado
- WHEN se refresca sin tocar el disco
- THEN el embedder no recibe ningún texto y el reporte dice 0 reindexados

#### Escenario: un doc cambió y otro se borró
- GIVEN `a.md` y `b.md` indexados
- WHEN se edita `a.md`, se borra `b.md` y se refresca
- THEN `a.md` tiene sólo sus pasajes nuevos, `b.md` no tiene ninguno, y el reporte dice 1 reindexado y 1 quitado

#### Escenario: otro modelo
- GIVEN un proyecto indexado con el modelo `m1`
- WHEN se refresca con un embedder `m2`
- THEN todos los docs se reindexan

#### Escenario: raíz que ya no existe
- GIVEN un proyecto indexado cuya raíz se borró
- WHEN se refresca
- THEN el refresco falla y los pasajes siguen ahí

#### Escenario: un doc con un vector inservible
- GIVEN `a.md` cuyo texto el embedder convierte en un vector con `NaN`, `b.md` sano y un `gone.md` indexado y borrado del disco
- WHEN se refresca
- THEN `b.md` queda indexado, `gone.md` pierde sus pasajes, `a.md` no tiene pasajes, y el reporte dice 1 reindexado, 1 quitado y `failed` con `a.md` y la causa

#### Escenario: cuenta distinta
- GIVEN un embedder que devuelve un vector menos que pasajes
- WHEN se refresca
- THEN el refresco falla con `VectorCount` y nada se indexa

#### Escenario: el último error
- GIVEN un proyecto cuyo último refresco falló
- WHEN otro refresco no corre porque había uno en curso, y después uno termina bien
- THEN `last_error` sigue con el error tras el primero y queda vacío tras el segundo

**Tests:** en `crates/clawg-core/src/memory/project_docs/mod.rs`: `plan_keeps_what_did_not_change_and_rewrites_what_did`, `plan_rewrites_every_doc_embedded_by_another_model` y `plan_of_an_empty_tree_drops_everything` (puros); `an_unchanged_project_embeds_nothing`, `a_changed_doc_replaces_its_passages_and_a_deleted_one_loses_them`, `another_model_reindexes_every_doc`, `a_missing_root_deletes_nothing`, `a_failed_embedding_keeps_the_doc_as_it_was`, `an_unusable_vector_skips_its_doc_and_the_rest_go_on`, `a_short_batch_still_aborts_the_refresh`, `the_last_error_lasts_until_a_refresh_succeeds`, `a_second_refresh_does_not_wait_for_the_first`, `an_unregistered_project_is_refused`, `a_root_that_was_not_accepted_is_not_read` y `refreshing_never_touches_memories`, contra un store en memoria y un directorio temporal; `a_doc_the_index_could_not_embed_fails_the_measurement` en `crates/clawg-core/src/eval_api.rs`.

### La cola del refresco

Un refresco no embebe doc por doc. Lee, enmascara y parte cada doc, busca sus vectores reutilizables (RM5) y lo deja en una cola (`Queue`, `mod.rs:580`; `refresh`, `mod.rs:546`) hasta que la cola se vacía: entonces `write_queued` (`mod.rs:742`) manda los textos a embeber de todos los docs de ese vaciado al embedder en **una** llamada y escribe cada doc. Así un doc de pocos pasajes no corre una tanda casi vacía del modelo, que rellena cada fila hasta la más larga de su tanda (`EMBED_BATCH` = 16, `crates/clawg-core/src/memory/embedding/embedder.rs:198`), y un doc grande no mezcla textos de largos muy distintos. El refresco retiene sólo los docs de su cola y no el árbol: el texto leído y el enmascarado se sueltan al terminar la vuelta del bucle (`mod.rs:521-525`).

- **El límite crece hasta el tope.** Los pasajes que la cola retiene, se reutilicen o no, MUST contar contra su límite (`Queue::admit`, `mod.rs:600`). El límite MUST empezar en `EMBED_BATCH` y duplicarse con cada vaciado hasta `QUEUE_PASSAGES` (512, `mod.rs:567`; `Queue::limit`, `mod.rs:591`), así los primeros docs de un primer índice se pueden buscar después de una tanda y no de 512 pasajes. La cola MUST vaciarse antes de que entre un doc que la pasaría del límite (si no está vacía), cuando llega al límite y al terminar el plan. Un doc sin pasajes MUST NOT mover ningún vaciado. La decisión es una función pura que recorren `refresh` y `queue_groups` (`mod.rs:619`), la agrupación que usa la evaluación ([`specs/eval`](../eval/spec.md), IC6).
- **Un doc grande.** Un doc con más pasajes que el límite MUST vaciarse solo: la cola se vacía antes de él si no está vacía, y él es su propio vaciado. Mientras el límite crece hay una excepción: el vaciado de antes lo duplica, y si el doc queda por debajo del límite nuevo (con la cola no vacía, entre límite + 1 y 2 × límite − 1 pasajes) los docs que siguen se le suman. En el tope el límite ya no crece, y un doc con más de `QUEUE_PASSAGES` pasajes va siempre solo. Ninguna llamada al embedder MUST retener más de `QUEUE_PASSAGES` pasajes, salvo que sea un solo doc.
- **Una llamada, ordenada de más tokens a menos.** Los textos a embeber de los docs de un vaciado MUST llegar al embedder en una sola llamada (`embed_passages`, `mod.rs:813`), concatenados en el orden del plan. Cuando son más de `EMBED_BATCH`, MUST ordenarse de más tokens a menos sobre la lista entera, con los empates en el orden del plan (`passage_order`, `mod.rs:864`), así cada tanda rellena sus textos hasta un largo parecido. Los tokens se cuentan como los recibe el modelo: con el prefijo de pasaje del embedder y cortados a su ventana (`passage_token_counts`, `embedder.rs:282`). Con `EMBED_BATCH` textos o menos en la llamada, MUST ir en el orden del plan y MUST NOT contarse sus tokens: una tanda rellena igual en cualquier orden. La reutilización decide qué se cuenta: sólo los textos que de verdad se embeben.
- **Sin tokenizer.** Los largos los cuenta el tokenizer del partidor que recibe el refresco (`TokenSplitter::tokenizer()`, `mod.rs:515`). Cuando el partidor no tiene tokenizer (`TokenSplitter::fallback()`, los tests del refresco, `CLAWG_TEST_EMBEDDER=fake` sin tokenizer), o contar falla, la llamada MUST ir en el orden del plan y el refresco MUST NOT fallar por eso (`passage_order` devuelve `None`, `mod.rs:865-868`): lo que pase después es lo que hace el embedder con esos textos.
- **Cada vector vuelve a su doc y a su pasaje.** Con un embedder cuyo vector depende sólo del texto, cada pasaje MUST guardar el vector de su propio texto, sea de su doc o de otro del vaciado, y lo que se escribe (`RefreshReport`, pasajes, ordinales, qué vector va con qué texto) MUST ser lo mismo que sin cola. Los vectores vuelven al orden de los textos (`in_passage_order`, `mod.rs:874`), cada doc toma los suyos según cuántos textos tenía (`mod.rs:843-854`) y `fill` (`mod.rs:671`) los pone en el orden de sus pasajes. Con el modelo real sólo pueden moverse los últimos bits de un vector, porque cambia con qué textos comparte su tanda; la tolerancia de `e5_golden` no se amplía ([`specs/storage`](../storage/spec.md), RM4).
- **Un vector inutilizable omite sólo su doc.** El doc dueño del texto MUST ir a `failed` con su motivo (`mod.rs:763-767`) y los demás docs del vaciado MUST escribirse. Los vectores de los docs que siguen no se corren: el reparto separa los de cada dueño antes de revisar ninguno (`mod.rs:847-852`).
- **Un error del embedder termina el refresco.** Si el embedder falla o devuelve otra cantidad de vectores que de textos, el refresco MUST terminar con `Embed` o `VectorCount`, que nombran el primer doc del vaciado (`mod.rs:822`), con `VectorCount.passages` igual a los textos de la llamada (`mod.rs:836-838`). Ningún doc del vaciado que falló MUST quedar escrito; los de vaciados anteriores MUST seguir escritos, y el refresco siguiente MUST planear el resto.
- **Se escribe en el orden del plan.** Después de su vaciado, cada doc MUST escribirse en una transacción propia (`replace_doc`, `mod.rs:935`), en el orden del plan (`mod.rs:759-785`), de modo que los ids de fila salgan como cuando se embebía doc por doc: `fuse` desempata por id de pasaje (`mod.rs:384`). `RefreshReport` MUST ser igual para las mismas entradas: sus campos son sumas y `failed` sigue el orden del plan.
- **Los tiempos siguen sumando.** `read`, `mask`, `split`, `lookup` y `write` se miden por doc. El tiempo de la llamada de un vaciado MUST repartirse entre sus docs según la parte de textos que aporta cada uno, en nanosegundos enteros y con el resto al último doc con textos (`embed_shares`, `mod.rs:793`), así que un doc sin textos no recibe nada. Un vaciado sin textos no reparte: su tiempo queda en la marca y lo toma la fase siguiente (`mod.rs:756-758`). `RefreshTiming::phases` MUST seguir sumando todo `index_seconds` y la línea del daemon (IC2) MUST NOT cambiar de forma. `timing.docs` sale en el orden en que terminan los docs, que puede no ser el del plan: ningún consumidor depende de él.

#### Escenario: un doc largo llega ordenado
- GIVEN un doc de 20 pasajes sin vectores guardados, con largos conocidos y un embedder falso que anota cada llamada
- WHEN se refresca
- THEN el embedder recibe una llamada de 20 textos, del más largo al más corto, los empates en el orden de los pasajes, y el pasaje *i* guarda el vector de su propio texto

#### Escenario: relleno menor
- GIVEN un doc de 20 pasajes que alternan 10 y 100 tokens
- WHEN se refresca
- THEN el relleno de las tandas que corre el modelo es 16 × 100 + 4 × 10 = 1640, no 2000

#### Escenario: la reutilización decide
- GIVEN un doc de 20 pasajes del que 10 tienen vector guardado
- WHEN se refresca
- THEN los 10 textos restantes llegan en el orden de los pasajes, sin contar tokens

#### Escenario: sin tokenizer
- GIVEN un doc de 20 pasajes y un refresco cuyo partidor no tiene tokenizer
- WHEN se refresca
- THEN llega en el orden de los pasajes y el refresco no falla

#### Escenario: docs chicos comparten la llamada
- GIVEN docs de pocos pasajes cuya suma cabe en el límite de la cola
- WHEN se refresca
- THEN el embedder recibe una sola llamada con los textos de todos, y cada blob es el de su texto; si son más de `EMBED_BATCH` textos llegan del más largo al más corto, y si son `EMBED_BATCH` o menos, en el orden del plan

#### Escenario: el límite crece
- GIVEN una cola con tope 64 y docs que llenan cada límite
- WHEN se suceden vaciados
- THEN los límites son 16, 32, 64, 64

#### Escenario: vaciar antes y al llegar
- GIVEN límite 16 y una cola con 10 pasajes
- WHEN llega un doc de 8, y luego uno de 6
- THEN se vacía antes del de 8; el de 8 entra solo; al llegar el de 6 la cola retiene 14 y no se vacía; con 2 más llega a 16 y se vacía

#### Escenario: un doc más grande que el tope
- GIVEN docs que suman más que `QUEUE_PASSAGES` y uno de más de `QUEUE_PASSAGES` pasajes
- WHEN se refresca
- THEN el grande va en una llamada solo y ninguna otra pasa de `QUEUE_PASSAGES` pasajes

#### Escenario: los reutilizados cuentan
- GIVEN dos docs de 16 pasajes indexados, y un cambio en un pasaje de cada uno
- WHEN se refresca
- THEN hace dos llamadas de un texto, porque cada doc llena el límite de 16 con sus pasajes

#### Escenario: el del medio
- GIVEN tres docs en una llamada y un vector no finito para un texto del segundo
- WHEN se refresca
- THEN sólo el segundo va a `failed`; el primero y el tercero se indexan, cada pasaje con el vector de su propio texto

#### Escenario: falla el segundo vaciado
- GIVEN dos vaciados y un embedder que falla en la segunda llamada
- WHEN se refresca, y después otra vez con un embedder sano
- THEN el primero termina en `Err` con los docs del primer vaciado escritos y los del segundo como estaban; el segundo indexa los que faltan

#### Escenario: ids por ruta
- GIVEN cuatro docs que comparten una llamada
- WHEN se refresca
- THEN los ids de fila crecen con la ruta, y el informe es el de un refresco doc por doc

#### Escenario: el reparto suma
- GIVEN un vaciado de 3, 1 y 6 textos y un tiempo de 10 ns
- WHEN se reparte
- THEN los docs reciben 3, 1 y 6 ns, y en general la suma es siempre el tiempo del vaciado

**Tests:** en `crates/clawg-core/src/memory/project_docs/mod.rs`, puros: `passage_order_is_none_up_to_one_batch_and_longest_first_above_it`, `in_passage_order_undoes_longest_first`, `the_queue_limit_starts_at_one_batch_and_doubles_up_to_the_cap`, `the_limit_stays_at_the_cap_through_many_flushes`, `the_queue_flushes_before_a_doc_that_would_pass_its_limit_and_when_it_reaches_it`, `a_doc_with_no_passages_moves_no_flush`, `a_doc_over_the_limit_is_a_flush_of_its_own`, `a_doc_between_the_limit_and_twice_it_joins_the_docs_after_it_while_the_limit_grows` y `embed_shares_split_the_time_by_texts_and_add_up_to_it`; de refresco, con embedders falsos: `a_doc_over_a_batch_reaches_the_embedder_longest_first`, `a_reordered_doc_keeps_each_passage_with_its_own_vector`, `a_reordered_doc_writes_what_an_unordered_one_wrote`, `reuse_decides_whether_a_doc_is_reordered`, `a_doc_of_one_batch_or_less_keeps_the_passage_order`, `without_a_tokenizer_a_doc_keeps_the_passage_order`, `small_docs_share_one_call_to_the_embedder`, `each_passage_of_a_shared_call_keeps_its_own_vector`, `a_doc_over_the_cap_goes_alone`, `no_call_holds_more_passages_than_the_cap_unless_it_is_one_doc`, `the_passages_a_doc_reuses_count_against_the_limit`, `an_unusable_vector_in_a_reordered_doc_skips_only_that_doc`, `an_unusable_vector_in_a_shared_call_skips_only_its_doc`, `an_embedder_error_keeps_the_docs_of_its_call_as_they_were`, `a_shared_call_writes_its_docs_in_plan_order` y `every_doc_of_a_shared_call_has_embed_time`; `queue_groups_are_the_calls_a_refresh_makes` en `crates/clawg-core/src/eval_api.rs`; `the_docs_timing_line_names_every_phase` en `crates/clawg-cli/src/daemon/api/docs.rs` fija que la línea del daemon no cambia de forma. Se conservan `a_short_batch_still_aborts_the_refresh` (ahora afirma que `VectorCount.passages` cuenta los textos de la llamada) y `an_unusable_vector_skips_its_doc_and_the_rest_go_on`. Los tests con el modelo real, ignorados: `docs_passages_keep_their_bits_in_either_order` y `sorting_across_docs_against_sorting_in_each_doc` (`mod.rs`), que cuentan cuántos vectores dan los mismos bits en cada orden.

### RM5. El refresco reutiliza los vectores de los pasajes que no cambiaron

Cuando un doc cambia (otro sha256), `refresh` (`crates/clawg-core/src/memory/project_docs/mod.rs:488`) MUST reutilizar el vector guardado de cada pasaje cuyo `indexed_text` entero (`breadcrumb`, `"\n\n"` y `body`; `crates/clawg-core/src/memory/project_docs/chunk.rs:28`) está entre los pasajes guardados de ese mismo doc, siempre que el `model_id` guardado del doc sea el del refresco (leído una vez, `mod.rs:503`, y con los vectores en la misma sentencia, `stored_vectors`, `mod.rs:682`). MUST embeber sólo los demás pasajes: `reuse_plan` (`mod.rs:657`) los separa, y `write_queued` (`mod.rs:742`) entrega a `embed_passages` (`mod.rs:813`) sólo esos textos, sin llamar al embebedor si el vaciado no tiene ninguno. Los reutilizados cuentan contra el límite de la cola ([«La cola del refresco»](#la-cola-del-refresco)).

- **Por valor.** MUST leer pares de texto y bytes del vector, nunca ids de fila (`replace_doc` borra y vuelve a insertar con ids nuevos). Un texto repetido en el doc MUST reutilizar en todos sus pasajes, y el vector es el de su primer pasaje.
- **Todo o nada.** El doc MUST seguir reemplazándose entero en **una** transacción (`replace_doc`, `mod.rs:935`); lo ya dicho sobre un embedder que falla, un vector inservible y la cuenta distinta no cambia.
- **Qué no reutiliza.** Un doc guardado con otro `model_id` MUST NOT reutilizar nada. Un archivo movido MUST NOT reutilizar nada, porque su ruta está en el `indexed_text`. Un doc que no cambió sigue sin re-embeberse.
- **`reused`.** `RefreshReport` (`mod.rs:76`) MUST llevar `reused`, los pasajes reutilizados (no los textos distintos). La línea `indexed the docs of …` (`refresh_line`, `crates/clawg-cli/src/daemon/api/docs.rs`) MUST mostrarlo.
- **Equivalencia.** El doc que queda MUST ser equivalente al de un reindexado completo: los mismos pasajes y, con un embebedor falso determinista, los mismos vectores byte a byte. Con el modelo real, fuera de CI, MUST coincidir con tolerancia de 1e-5 por componente o coseno ≥ 1 − 1e-6 (`a_partly_reused_doc_matches_a_full_reindex_within_tolerance`, `#[ignore]`).
- **Deriva.** Un pasaje sin cambios conserva su vector hasta que cambie el `model_id` o se reindexe. Si el contrato cambia sin que cambie el id, esa deriva también alcanza a los pasajes sin cambios de un doc cambiado, como hoy alcanza a un doc que no cambia (`plan_refresh`, `mod.rs:190`). El contrato y su id los fija un test ([`specs/storage`](../storage/spec.md), RM4).
- **Un refresco a la vez.** No cambia. `DocIndex::begin` (`mod.rs:278`) ya impide que otro refresco cambie lo leído antes de que se escriba, y `same_model` (`crates/clawg-core/src/memory/embedding/idle_embedder.rs:262`) rechaza una recarga con otro id, así que no hace falta descartar lo reutilizado si la sesión cambia.

#### Escenario: se edita una sección
- GIVEN un doc indexado de varios pasajes y un embebedor falso que anota los textos que le piden
- WHEN se edita una sección y se refresca
- THEN el embebedor recibe sólo los pasajes que cambiaron, cada vector reutilizado es el blob que estaba guardado, `reused` cuenta los demás pasajes, y el doc es idéntico byte a byte al de un reindexado completo con el mismo embebedor

#### Escenario: un texto repetido
- GIVEN un doc con dos pasajes de igual `indexed_text`, que cambia en otra sección
- WHEN se refresca
- THEN ninguno de los dos se embebe y `reused` los cuenta a los dos

#### Escenario: otro modelo, o un archivo movido
- GIVEN un doc indexado con el modelo `m1`
- WHEN se refresca con `m2`, o el mismo contenido aparece bajo otra ruta
- THEN se embeben todos sus pasajes y `reused` es 0

#### Escenario: el embebedor falla
- GIVEN un doc cambiado con pasajes reutilizables y un embebedor que falla en los demás
- WHEN se refresca
- THEN el doc queda como estaba y el siguiente refresco lo reintenta

**Tests:** `an_edited_doc_embeds_only_the_passages_that_changed`, `a_partly_reused_doc_equals_a_full_reindex`, `a_reused_vector_is_the_stored_blob`, `a_repeated_text_is_reused_in_all_its_passages`, `a_repeated_text_takes_the_blob_of_its_first_passage`, `a_doc_of_another_model_reuses_nothing`, `a_moved_file_reuses_nothing`, `a_failed_embedding_of_the_rest_keeps_the_doc_as_it_was` y `reused_counts_passages_not_distinct_texts` (`project_docs/mod.rs`); `the_docs_log_line_shows_the_reused_passages` (`crates/clawg-cli/src/daemon/api/docs.rs`). Se conservan `an_unchanged_project_embeds_nothing`, `another_model_reindexes_every_doc` y `a_second_refresh_does_not_wait_for_the_first`. `plan_refresh` no cambia.

### IC1. El refresco mide sus fases

`refresh` (`crates/clawg-core/src/memory/project_docs/mod.rs:488`) MUST medir con `Instant`, por doc, el tiempo de cada fase y MUST devolverlo aparte de `RefreshReport`, en un `RefreshRun { report, timing }` (`RefreshRun`, `mod.rs:153`; `RefreshTiming`, `:133`; `DocTiming`, `:120`; `DocPhases`, `:96`). `RefreshReport` se compara por igualdad en los tests del refresco (`an_unchanged_project_embeds_nothing`, `a_changed_doc_replaces_its_passages_and_a_deleted_one_loses_them`, `a_doc_left_out_is_neither_indexed_nor_counted`, `mod.rs:1189`, `:1209` y `:1243`) y MUST NOT ganar un campo que dependa del reloj; `try_refresh` entrega sólo el `report` (`mod.rs:358`), así que `RefreshOutcome` no cambia. Las fases son siete:

| Fase | Qué cubre |
|---|---|
| `scan` | Recorrer, leer y hashear todo el árbol, más las huellas guardadas, el plan y lo que se arma antes del bucle (`mod.rs:496-514`). Una vez por refresco, no por doc |
| `read` | `corpus::read` del doc a reindexar (`mod.rs:525-526`) |
| `mask` | `redact` (`mod.rs:532-533`) |
| `split` | `passages` (`mod.rs:534-535`) |
| `lookup` | Los vectores guardados del doc y `reuse_plan` (`mod.rs:536-545`) |
| `embed` | La llamada al embedder del vaciado (`embed_passages`, `mod.rs:755`), repartida entre los docs del vaciado según sus textos (`embed_shares`, `mod.rs:758`) |
| `write` | `fill`, los contadores y `replace_doc` de cada doc (`mod.rs:770-783`), y `remove_docs` (`:556`) |

Entre dos fases no queda trabajo sin medir: cada una empieza donde terminó la anterior (`lap`, `mod.rs:640`), así que las fases suman todo el tiempo del bucle. La remoción de los docs que ya no están se mide aparte (`RefreshTiming::remove`) y `RefreshTiming::phases` (`mod.rs:144`) la suma a `write`.

Lo que el refresco devuelve de cada doc reindexado MUST llevar su ruta relativa, su `DocKind` (`crates/clawg-core/src/memory/project_docs/corpus.rs:37`), cuántos pasajes escribió y la duración de `read`, `mask`, `split`, `lookup`, `embed` y `write`. Un doc que no se pudo leer, o que quedó como estaba por un vector inservible, lleva su entrada con cero pasajes y las fases que alcanzó a recorrer. La ruta sirve para repartir por área ([`specs/eval`](../eval/spec.md), IC7) y MUST NOT llegar a ningún archivo de resultados. La medición MUST ser pura (`Duration` y conteos). El refresco MUST escribir exactamente lo que escribía: los mismos docs, pasajes, vectores y huellas, y el mismo `RefreshReport`.

#### Escenario: los tiempos no tocan el reporte
- GIVEN dos refrescos del mismo árbol, uno de los cuales entrega también sus tiempos
- WHEN se comparan los `RefreshReport`, los pasajes y los vectores guardados
- THEN son iguales byte a byte

#### Escenario: una fase por doc
- GIVEN un árbol con `a.md`, `b.md` y `c.rs` y un embedder falso que no tarda
- WHEN se refresca
- THEN los tiempos traen una entrada por doc reindexado, con su ruta, su tipo y su cantidad de pasajes, y un `scan` aparte

#### Escenario: nada cambió
- GIVEN un proyecto ya indexado
- WHEN se refresca sin tocar el disco
- THEN los tiempos no traen ningún doc, `embed` vale cero, `write` es sólo la llamada a `remove_docs`, que vuelve sin tocar el store cuando no hay nada que quitar (`mod.rs:971-973`): casi cero, no cero, y `scan` está medido

#### Escenario: un doc que no se leyó
- GIVEN un doc que desaparece entre el recorrido y la lectura (`mod.rs:525-531`)
- WHEN se refresca
- THEN no entra a los pasajes ni a `RefreshReport::indexed`, cuenta como saltado, y su `read` cuenta igual en el total de la fase

**Tests:** en `crates/clawg-core/src/memory/project_docs/mod.rs`: `a_refresh_times_each_phase_of_every_doc` (embedder falso, árbol temporal), `timing_does_not_change_what_a_refresh_writes` (compara índices, byte a byte, de dos refrescos), `an_unchanged_refresh_has_no_doc_timings`, `a_refresh_times_a_doc_whose_vector_is_unusable` y `a_doc_that_was_not_read_still_counts_its_read_time` (la suma pura de `RefreshTiming::phases`); `an_index_run_carries_the_timings_of_the_refresh` en `crates/clawg-core/src/eval_api.rs`. La rama de un doc que desaparece entre el recorrido y la lectura no tiene una prueba propia: nada permite provocar esa carrera. Las aserciones de los tests de `RefreshReport` no cambian; el único que llama `refresh` directamente (`a_doc_left_out_is_neither_indexed_nor_counted`) lee el reporte de lo que devuelve.

### IC2. La línea del daemon

Después de `indexed the docs of …` (`refresh_docs`, `crates/clawg-cli/src/daemon/api/docs.rs`) el daemon MUST escribir una línea `info`, armada por `refresh_timing_line` (`api/docs.rs`):

```
docs refresh of {project_id}: done in {s} s: scan {s}, read {s}, mask {s}, split {s}, lookup {s}, embed {s}, write {s}
```

con `done in` el tiempo total del refresco y cada fase en segundos, `read` a `write` sumados sobre los docs, en el formato de segundos del resumen de una importación (`seconds`, `crates/clawg-core/src/memory/portability/timing.rs:102`, que usa `Summary`, `:180`): una cifra decimal. La línea MUST salir sólo cuando el refresco terminó bien, sin nombres de doc ni rutas. `refresh_line` (`api/docs.rs`) MUST NOT cambiar. MUST NOT haber series nuevas en `metrics.db`: `record_refresh` (`api/docs.rs`) sigue registrando `docs.refresh.duration` y `docs.refresh.files` y nada más.

#### Escenario: la línea
- GIVEN los tiempos de un refresco con `scan` 0,5 s, `read` 0,25 s, `mask` 0,5 s, `split` 1 s, `lookup` 0 s, `embed` 3 s y `write` 0,75 s, y 6 s de total
- WHEN se arma la línea
- THEN es `docs refresh of p: done in 6.0 s: scan 0.5, read 0.2, mask 0.5, split 1.0, lookup 0.0, embed 3.0, write 0.8`, cada valor con el formato de `seconds`

#### Escenario: lo demás no cambia
- GIVEN un `RefreshReport` con `docs: 4, indexed: 2, removed: 1, skipped: 3, passages: 9, reused: 7`
- WHEN se arma `refresh_line`
- THEN sigue siendo `indexed the docs of p: 4 docs, 2 reindexed, 1 removed, 3 skipped, 9 passages, 7 reused`

**Tests:** `the_docs_timing_line_names_every_phase` (función pura que arma la línea, con una tabla de duraciones) y `the_docs_log_line_shows_the_reused_passages` en `crates/clawg-cli/src/daemon/api/docs.rs`; `a_docs_search_records_the_refresh_and_how_long_it_waited_for_it`, que fija las series de `metrics.db`, en `crates/clawg-cli/tests/api.rs`.

### ST1. El índice guarda en memoria el refresco que corre

Mientras un refresco de un proyecto está tomado, `DocIndex` MUST guardar su disparador y la hora en que empezó, en milisegundos Unix. Cuando el refresco conoce su plan MUST guardar cuántos archivos va a indexar, y MUST sumar uno por cada archivo terminado. Antes del plan, el total MUST NOT tener valor: el refresco todavía recorre el árbol.

Cuando el refresco se suelta, termine como termine, el índice MUST dejar de mostrarlo como en curso.

Definiciones de este requisito:

- **Disparador:** quién empezó el refresco. `registration`: un registro del proyecto que pide indexar (`DocIndex::begin`). `search`: una búsqueda sobre un índice que lleva más de `REFRESH_INTERVAL` sin refrescar (`DocIndex::begin_if_due`).
- **Plan:** qué archivos el refresco vuelve a indexar, cuáles deja y cuáles saca (`plan_refresh`). Se conoce después de recorrer el árbol.
- **Archivo terminado:** un archivo del plan que el refresco ya escribió en el índice, o que dejó como estaba porque no pudo leerlo o porque uno de sus vectores no sirvió.

#### Escenario: un refresco a mitad
- GIVEN un proyecto con dos archivos por indexar y un embedder que deja pasar el primero y retiene el segundo
- WHEN se lee el estado del proyecto
- THEN dice que corre, con 1 archivo hecho de 2
- AND su disparador y su hora de comienzo

#### Escenario: los archivos que no se escriben también cuentan
- GIVEN un plan de dos archivos, uno de ellos con un vector que no sirve
- WHEN el refresco termina
- THEN avisó dos archivos terminados

**Tests:** `the_status_follows_a_refresh_from_its_plan_to_its_end`, `a_refresh_reports_its_plan_and_each_file_it_finishes` y `a_claimed_refresh_shows_as_running_until_it_is_released` (`crates/clawg-core/src/memory/project_docs/mod.rs`).

### ST2. El índice guarda en memoria el último refresco que terminó

Cuando un refresco termina, `DocIndex` MUST guardar, antes de soltarlo, su disparador, cuándo empezó y cuándo terminó, y

- si terminó bien, lo que hizo: archivos en disco, reindexados, sin cambios, sacados, salteados y dejados como estaban, y pasajes escritos y reutilizados;
- si falló, su causa, sin cuentas.

Un refresco que termina reemplaza al anterior: uno que termina bien borra la causa del que falló. `DocIndex::last_error`, que alimenta el `warning` de una búsqueda, da la causa del último refresco que terminó mal, hasta que uno termina bien.

Un refresco tomado que se suelta sin haber corrido MUST NOT cambiar el último.

#### Escenario: termina bien
- GIVEN un refresco que indexó 2 archivos
- WHEN se lee el estado
- THEN no corre, y el último tiene `finished_at_ms` ≥ `started_at_ms` y `indexed` 2, sin `error`

#### Escenario: falla
- GIVEN un refresco cuyo embedder falla
- WHEN se lee el estado
- THEN el último tiene la causa en `error` y no tiene cuentas

**Tests:** `the_status_follows_a_refresh_from_its_plan_to_its_end`, `a_failed_refresh_leaves_its_cause_until_one_succeeds` y `a_claimed_refresh_shows_as_running_until_it_is_released` (`crates/clawg-core/src/memory/project_docs/mod.rs`).

### ST4. Una línea de log cuando el refresco conoce su plan

Cuando un refresco del daemon conoce su plan, y antes de indexar el primer archivo, el daemon MUST escribir en su log, a nivel `info`:

```
docs refresh of <project_id>: started by <registration|search>: <n> to index, <n> unchanged, <n> to remove
```

Las dos líneas del final (`indexed the docs of …` y `docs refresh of …: done in …`, IC2) salen después, cuando el refresco termina. Un refresco que falla antes del plan (una raíz que ya no existe) no escribe la línea: su fallo ya se escribe.

#### Escenario: un registro que pide indexar
- GIVEN un daemon y una carpeta con un `README.md`
- WHEN se registra la carpeta con `index_docs`
- THEN el log tiene `docs refresh of <id>: started by registration: 1 to index, 0 unchanged, 0 to remove`

**Tests:** `the_docs_start_line_names_the_project_the_trigger_and_the_plan` (`crates/clawg-cli/src/daemon/api/docs.rs`) y `status_shows_the_docs_index_and_the_log_says_when_a_refresh_starts` (`crates/clawg-cli/tests/binary.rs`).

### ST6. Se cuentan archivos

El avance MUST contarse en archivos del plan, no en pasajes. `files_total` es la cantidad de archivos por reindexar; los que el plan deja como están no entran, y sacar los que ya no existen no suma.

**Tests:** los de ST1.

## Secretos

El texto de un doc MUST pasar entero por `redact` (`crates/clawg-core/src/memory/domain/redact.rs:235`; `project_docs/mod.rs:532`) antes de trocearse. Ningún pasaje, vector ni entrada léxica MUST contener un secreto que reconozca el detector de [`specs/secrets`](../secrets/spec.md) (R1); una marca privada abierta en un doc enmascara, en el índice, hasta el próximo cierre o el final del archivo. La huella usa los bytes del disco, sin enmascarar.

#### Escenario
- GIVEN `docs/setup.md` con una clave `sk-ant-…` de formato válido
- WHEN se refresca y se busca la clave literal
- THEN ningún pasaje la contiene y la búsqueda no la devuelve

**Test:** `a_secret_in_a_doc_never_reaches_the_index` en `project_docs/mod.rs`.

## Búsqueda

`POST /v1/projects/docs/search` (`search_docs`, `crates/clawg-cli/src/daemon/api/docs.rs`; la ruta, en `router`), con token, recibe `{ "project_id": "...", "query": "...", "limit": n }` (`deny_unknown_fields`) y responde `{ "hits": [{ "path", "breadcrumb", "text", "score" }], "docs": <n>, "indexing": <bool>, "warning"?: "..." }`. `docs` es cuántos docs tiene el índice del proyecto.

- En este orden: una `query` vacía o sólo de espacios MUST dar 400; un `project_id` sin raíz registrada MUST dar 404; una raíz sólo registrada MUST dar 403, sin refrescar ni buscar.
- El `error` del 403 (`not_accepted`, `crates/clawg-cli/src/daemon/api/docs.rs`) MUST decir qué raíces lee el daemon y nombrar la raíz y el comando con que el usuario la acepta. Cuando el perfil del daemon no es `prod`, el comando lleva su `--profile`: «clawg reads the files of the projects the user added, and of a folder the MCP client has open or a bridge was started in when that folder has a .git or a manifest and is not the home directory or a filesystem root; `<raíz>` is neither. Ask the user to run ``clawg projects add "<raíz>" --profile dev`` if they want it searched, then call again». La raíz va entre comillas dobles, salvo que tenga `$`, `` ` ``, `"` o `!`, que un shell expande o corta ahí, o una barra invertida que un shell POSIX lee ahí como escape: dos seguidas, como en una raíz UNC (`\\servidor\recurso`), o una al final, antes de la comilla que cierra. Una barra sola delante de otro carácter, como en `C:\work\app`, no cambia nada. En esos casos va entre comillas simples, con cada `'` cerrada, escapada y vuelta a abrir (`shell_quoted`), para que el comando que copia el usuario agregue esa raíz y no otra. PowerShell escribe una `'` dentro de comillas simples como `''`, y ninguna forma vale para los dos shells, así que una raíz entre comillas simples con una `'` nombra dos comandos, cada uno con el `--profile` del daemon: «… run ``clawg projects add '\\servidor\it'\''s'`` in a POSIX shell or ``clawg projects add '\\servidor\it''s'`` in PowerShell if they …». Lo arma el daemon, que sabe su perfil, así que también lo lee bien un puente de una versión anterior.
- Con el embedder sin cargar o fallado MUST responder como `POST /v1/search` (503 con el mismo cuerpo, [`specs/ingest`](../ingest/spec.md)). Se comprueba después del 404 y del 403.
- `limit` MUST tomar 5 si falta (`DEFAULT_DOCS_LIMIT`, `api/docs.rs`) y MUST quedar entre 1 y 20 (`clamp_docs_limit`, `api/docs.rs`; `MAX_DOCS_LIMIT`, `api/docs.rs`): 0 vale 1.
- Si el último refresco del proyecto empezó hace 60 s o más (`REFRESH_INTERVAL`, `mod.rs:34`) o nunca empezó, y no hay uno en curso, MUST tomar la marca (`begin_if_due`, `needs_refresh`) y lanzar el refresco en una tarea propia (`refresh_docs_in_background`, `api/docs.rs`), que MUST seguir hasta el final aunque la petición se cancele. MUST esperarlo a lo sumo 3 s (`REFRESH_GRACE`, `api/docs.rs`), o 20 s si el índice del proyecto está vacío (`FIRST_INDEX_WAIT`, `api/docs.rs`), y después buscar en lo que haya indexado.
- Si hay un refresco del proyecto en curso que no lanzó esta búsqueda y el índice del proyecto está vacío (el primero, que suele lanzar el registro del puente un momento antes), MUST esperarlo hasta `FIRST_INDEX_WAIT` antes de buscar, para no contestar "los docs no dicen nada" mientras se arman. Con un índice ya armado no espera: contesta con lo que hay.
- Un refresco fallido MUST NOT impedir la búsqueda sobre lo que ya está indexado. Mientras el proyecto tenga guardado el error de su último refresco ([«Refresco incremental»](#refresco-incremental)), sea de la búsqueda o de uno en segundo plano, la respuesta MUST traerlo en `warning`.
- `indexing` MUST ser `true` si un refresco del proyecto está en curso al responder.
- La búsqueda (`search`, `mod.rs:399`) MUST combinar dos listas, cada una de hasta 50 pasajes del proyecto (`CANDIDATES_PER_CHANNEL`, `mod.rs:39`): los vecinos más cercanos al vector de la consulta (rol `Query`) y los mejores por BM25 de FTS5 con la misma expresión de consulta que usa la búsqueda léxica de memorias (`fts_match_expression` con `MAX_LEXICAL_TOKENS`, `crates/clawg-core/src/memory/retrieval/search.rs:748` y `:728`). MUST fusionarlas por rango recíproco (`fuse`, `mod.rs:384`: `1 / (60 + rango)`, rango desde 1, sumado si un pasaje está en las dos; `RRF_K`, `mod.rs:44`), ordenar por puntaje y desempatar por id de pasaje menor. Usa rangos y no el piso de coseno ni el bono léxico de las memorias, que se calibraron sobre otro corpus.
- MUST NOT devolver pasajes de otro proyecto.
- `text` MUST ser el cuerpo del pasaje, sin el breadcrumb repetido.

#### Escenario: por sentido
- GIVEN un proyecto con un pasaje sobre "volcar la cola de ingesta a disco al apagar" y otro sobre "elegir el puerto"
- WHEN se busca "¿qué pasa con los saves pendientes si paro el daemon?"
- THEN el primer hit es el pasaje de la cola

#### Escenario: por identificador
- GIVEN un pasaje que menciona `CHUNK_MAX_TOKENS` y nada más parecido
- WHEN se busca `CHUNK_MAX_TOKENS`
- THEN ese pasaje está en los hits aunque su vector no sea el más cercano

#### Escenario: aislamiento
- GIVEN dos proyectos con el mismo `README.md`
- WHEN se busca en el primero
- THEN todos los hits son del primero

#### Escenario: muchos docs cambiados
- GIVEN un proyecto indexado cuyo `a.md` cambió y al que se le agregó `b.md`, y un embedder que no termina de embeber pasajes
- WHEN se buscan sus docs y el proyecto está vencido
- THEN la respuesta llega antes de `REFRESH_GRACE` más un margen, con `indexing: true` y el pasaje viejo de `a.md`
- AND al soltar el embedder el refresco termina, y la búsqueda siguiente trae el pasaje nuevo de `a.md`, `docs: 2` e `indexing: false`

#### Escenario: una edición chica
- GIVEN un proyecto indexado cuyo `a.md` cambió, con el embedder falso
- WHEN se buscan sus docs y el proyecto está vencido
- THEN la misma respuesta trae el pasaje nuevo e `indexing: false`

#### Escenario: la petición se va
- GIVEN el proyecto de «muchos docs cambiados», con el embedder detenido
- WHEN el cliente corta la búsqueda que lanzó el refresco antes de la respuesta, y después se suelta el embedder
- THEN el refresco termina y el índice tiene los dos docs

#### Escenario: refresco de fondo fallido
- GIVEN una raíz con un `README.md` y un embedder que falla al embeber pasajes y no consultas
- WHEN se registra con `index_docs: true`, el refresco de fondo termina, y se buscan sus docs
- THEN la respuesta es 200 con `warning` que nombra el error del embedder

#### Escenario: raíz no aceptada
- GIVEN un daemon `dev` y una raíz sólo registrada con un `README.md`
- WHEN se buscan sus docs
- THEN la respuesta es 403, su `error` contiene ``clawg projects add "<raíz>" --profile dev``, y el índice no tiene filas de ella

**Tests:** `fuse_adds_the_reciprocal_ranks_of_both_lists`, `fuse_breaks_ties_by_id_and_stops_at_the_limit`, `search_finds_a_passage_by_meaning`, `search_finds_an_identifier_lexically`, `search_never_crosses_projects`, `waiting_for_a_running_refresh_ends_when_it_does`, `a_refresh_is_due_again_only_after_the_interval` y `begin_if_due_claims_only_a_due_idle_project` en `crates/clawg-core/src/memory/project_docs/mod.rs`; `a_docs_search_returns_five_by_default_and_never_more_than_twenty` y `the_refusal_names_the_command_for_the_daemons_profile` (puro) en `crates/clawg-cli/src/daemon/api/docs.rs` (mod tests); en `crates/clawg-cli/tests/api.rs`: `docs_search_indexes_on_first_use_and_answers`, `docs_search_takes_at_most_the_limit`, `docs_search_of_an_unregistered_project_is_404`, `searching_the_docs_of_a_root_that_was_not_accepted_is_forbidden`, `docs_search_with_an_empty_query_is_a_bad_request`, `docs_search_waits_for_the_embedder_like_any_search`, `docs_search_needs_a_token`, `a_root_that_vanished_still_answers_from_its_index`, `a_search_during_the_first_index_waits_for_it`, `a_search_answers_from_the_index_while_a_long_refresh_runs`, `a_small_edit_is_found_by_the_search_that_refreshes`, `the_refresh_outlives_the_search_that_started_it` y `a_background_refresh_that_failed_warns_the_next_search`.

## Un registro que lo pide indexa la raíz en segundo plano

Cuando `POST /v1/projects` trae `index_docs: true` y, después del registro, la raíz está aceptada (`RegisterOutcome::index_docs`), el daemon MUST lanzar un refresco del índice de esa raíz (`RegisterOutcome::root_id`) en segundo plano. Ese refresco espera a que el embedder deje de estar en `loading` (`spawn_doc_refresh`, `crates/clawg-cli/src/daemon/api/docs.rs`; llamado en `register`, de `api/projects.rs`; corre el mismo `refresh_docs`, que el refresco de una búsqueda). Un registro sin `index_docs`, o con `false`, MUST NOT lanzarlo, aunque la raíz ya estuviera aceptada: la marca se guarda igual y sólo sube ([`specs/project`](../project/spec.md), R4). Tampoco lo lanza un registro que deja la raíz sólo registrada. Los hooks registran la raíz en cada `session-start` y cada `user-prompt-submit` sin `index_docs`. Si cada registro refrescara, cada prompt recorrería y hashearía el índice entero, embebería lo que cambió y mantendría cargado el modelo. La frescura del índice queda a cargo de la búsqueda, que refresca un índice de más de `REFRESH_INTERVAL` ([«Búsqueda»](#búsqueda)). La respuesta del registro MUST NOT esperar el refresco y MUST NOT cambiar de forma. Un refresco fallido, o un embedder que no cargó, MUST quedar en el log como warn y MUST NOT afectar el registro. El error de un refresco fallido MUST quedar además como el último del proyecto, que la búsqueda siguiente nombra en `warning`.

El puente registra su propia raíz antes de su primera herramienta, pidiendo indexarla cuando es un proyecto ([arriba](#el-puente-acepta-su-raíz-sola-sólo-si-es-un-proyecto); [`specs/project`](../project/spec.md), R6). Así, el primer indexado empieza con la sesión y no con la primera búsqueda. `clawg projects add` también lo pide ([abajo](#clawg-projects-add)).

#### Escenario: un registro que lo pide
- GIVEN una raíz con un `README.md`
- WHEN se registra con `index_docs: true`
- THEN la respuesta es 200 y, poco después, el índice del proyecto tiene ese doc

#### Escenario: un hook registra una raíz ya aceptada
- GIVEN una raíz registrada con `index_docs: true` cuyo índice tiene su `README.md`, y un `NOTES.md` que se escribió después
- WHEN se registra otra vez sin `index_docs`
- THEN la respuesta es 200, la raíz sigue aceptada y su índice sigue con un doc

**Tests:** `registering_a_root_indexes_its_docs_in_the_background`, `a_root_registered_without_its_docs_is_not_indexed` y `registering_an_accepted_root_without_asking_leaves_its_index_alone` en `crates/clawg-cli/tests/api.rs`.

## `clawg projects add`

`clawg projects add <RUTA> [--profile P]` (`add`, `crates/clawg-cli/src/projects.rs:23`; rama en `crates/clawg-cli/src/main.rs:225-253`) es el camino por el que el usuario, no el modelo, acepta una raíz que no es la de un puente. MUST:

- resolver la raíz de RUTA con `ProjectIdentity::resolve` ([`specs/project`](../project/spec.md), R1);
- registrarla con `index_docs: true` y con el id viejo de RUTA si difiere, a través del daemon que está corriendo;
- fallar con `AddError::NotADirectory` sin llamar al daemon si la raíz no es un directorio;
- al terminar, imprimir `added <raíz> as project <id>; the daemon is indexing its files in the background`.

MUST NOT abrir la base ni arrancar un daemon. Sin daemon falla como `clawg undelete`, con el texto de `memories::explain_unavailable`. El daemon también rechaza con 400 un registro con `index_docs: true` cuya raíz no es un directorio, sin crear la fila ([`specs/project`](../project/spec.md), R4).

#### Escenario
- GIVEN un daemon corriendo y una raíz sólo registrada `<tmp>/other`, en la que la búsqueda de docs da 403
- WHEN el usuario corre `clawg projects add <tmp>/other/docs`
- THEN imprime la raíz `<tmp>/other` con su id, `<tmp>/other` queda aceptada, y una búsqueda posterior de sus docs responde con su `README.md`

**Tests:** `projects_add_takes_a_path_and_a_profile` (parseo) en `crates/clawg-cli/src/cli.rs`; `adding_a_project_lets_its_docs_be_searched` y `adding_a_path_that_is_not_a_directory_is_refused` en `crates/clawg-cli/src/projects.rs`; `registering_a_missing_root_to_index_it_is_a_bad_request` en `crates/clawg-cli/tests/api.rs`.

## Herramienta MCP `search_project`

El puente MUST ofrecer `search_project(query, project_path?, limit?)` (`SearchProjectArgs`, `crates/clawg-cli/src/mcp/server.rs:226`; `search_project_impl`, `server.rs:1202`). La herramienta resuelve y registra el proyecto como las demás ([`specs/project`](../project/spec.md), R3 y R6) y llama a la búsqueda de arriba. Pide indexar sólo una carpeta abierta, y sólo cuando es un proyecto, así que con un `project_path` que no está abierto, o en una carpeta que no es un proyecto, busca únicamente en una raíz que el usuario ya agregó. No lleva `agent_id`: la documentación es del proyecto, no de un agente, así que no hay sharing ni visibilidad que aplicar. Sin proyecto (ni `project_path` ni una carpeta abierta) MUST fallar diciendo que se pase `project_path`, y con varias carpetas abiertas MUST negarse sin leer, listándolas ([`specs/mcp`](../mcp/spec.md), BI7). Una raíz cuyo id ya pertenece a otra raíz MUST fallar como en las demás herramientas ([`specs/project`](../project/spec.md), R6).

La descripción de `project_path` (`server.rs:233-235`) MUST decir que, por defecto, se busca en la carpeta que el cliente tiene abierta o, si no, en el directorio en que arrancó el puente, que con varias se pasa la que se pregunta, y que una carpeta que no está abierta se busca sólo después de que el usuario la agregue con `clawg projects add`.

La salida (`format_docs`, `crates/clawg-cli/src/mcp/tools.rs:678`) MUST ser, por hit, una línea `[n] <breadcrumb>` seguida del texto del pasaje entero, separados por una línea en blanco. Además:

- si `indexing` es `true`, MUST empezar avisando que el índice todavía se está armando y que los resultados pueden estar incompletos;
- si hay `warning`, MUST nombrarlo antes de los resultados (`The index could not be refreshed (…); these results are from before.`);
- si no hay hits, MUST decirlo, y MUST distinguir un índice vacío y sin refresco en curso ("No docs are indexed…") de uno que no tiene ningún pasaje que coincida;
- un 403 del daemon (raíz sólo registrada) MUST devolverse como error de la herramienta con el texto del daemon tal cual, sin el prefijo `daemon returned 403:` (`server.rs:1220`);
- un 404 sin cuerpo de error de un daemon que no conoce la ruta MUST explicarse como un daemon más viejo que el puente, que hay que reiniciar con `clawg stop`.

#### Escenario: ruta ajena
- GIVEN un puente `dev` en `<tmp>/repo` y otra carpeta `<tmp>/other` con un `README.md`
- WHEN `search_project` recibe `project_path: <tmp>/other`
- THEN es un error que empieza con el texto del daemon y contiene ``clawg projects add "<tmp>/other" --profile dev``, y el índice no tiene filas de `<tmp>/other`

#### Escenario: la raíz del puente
- GIVEN un puente en `<tmp>/repo`, con `.git`, y un `README.md`
- WHEN `search_project` recibe la consulta sin `project_path`
- THEN responde con el pasaje del `README.md` bajo su breadcrumb

#### Escenario: la raíz del puente no es un proyecto
- GIVEN un puente en una carpeta sin `.git` ni manifiesto, con un `README.md`
- WHEN `search_project` recibe la consulta sin `project_path`
- THEN es el error del 403, como con una ruta ajena

Las instrucciones del servidor (la apertura de `crates/clawg-cli/src/mcp/protocol.md`, que `opening` arma en `protocol.rs:33` y entrega en `server.rs:1534`) MUST nombrar `search_project` para preguntas sobre cómo funciona el proyecto (su diseño, convenciones, comandos o dónde está implementado algo), antes de abrir archivos. La descripción de la herramienta (`server.rs:1491-1499`) y las instrucciones MUST decir que busca en los docs y en el código del proyecto. `recall_context` no consulta este índice.

**Tests:** `search_project_lists_each_hit_under_its_breadcrumb`, `search_project_reads_the_docs_of_its_own_root`, `search_project_does_not_read_a_root_the_user_did_not_add`, `a_bridge_in_a_folder_that_is_not_a_project_indexes_nothing` e `instructions_say_when_to_search_the_project` en `crates/clawg-cli/src/mcp/server.rs`; `docs_are_numbered_under_their_breadcrumbs`, `search_project_warns_while_indexing`, `an_empty_index_and_no_match_read_differently` y `a_failed_refresh_is_named_before_the_results` en `crates/clawg-cli/src/mcp/tools.rs`. El conteo de herramientas (once) está en `every_tool_is_registered_under_its_wire_name` (`server.rs`) y en los tests de `handshake.rs` ([`specs/mcp`](../mcp/spec.md)).

## Indexar no cambia las memorias

Con un proyecto indexado, `search_all_memories`, `POST /v1/search`, `POST /v1/context`, `search_memory` y `recall_context` MUST devolver exactamente lo mismo que sin índice: ninguna de esas rutas lee las tablas del índice. El detalle de lo que no cambia está en [`specs/retrieval`](../retrieval/spec.md) («Indexar un proyecto no cambia la búsqueda de memorias»).

**Tests:** `indexing_docs_leaves_memory_search_unchanged` y `refreshing_never_touches_memories` en `project_docs/mod.rs`.

## Datos de la versión anterior

Una base migrada hasta V11, con memorias, conclusiones y proyectos, MUST abrir con V12 sin cambiar ninguna fila, y las cuatro tablas del índice MUST existir vacías.

Una base migrada hasta V12, con memorias, proyectos y un índice de docs, MUST abrir con V13 (`crates/clawg-core/migrations/V13__project_index_docs.sql`) sin cambiar ninguna fila de memorias, de `project` ni del índice. Cada fila de `project` MUST quedar con `index_docs = 1`: una raíz registrada antes se registró trabajando en ella, así que sigue indexada. Una raíz que se registra después sin pedir indexar entra con 0, porque el registro siempre nombra la columna ([`specs/project`](../project/spec.md), R4).

La apertura sigue la regla de [`specs/storage`](../storage/spec.md) (snapshot `pre-migration` antes de aplicar la migración pendiente).

#### Escenario
- GIVEN una base en V12 con dos memorias, las raíces `/work/repo` y `/work/web` en `project` y un pasaje indexado de `/work/repo`
- WHEN se abre con la versión actual
- THEN las filas son idénticas y las dos raíces están aceptadas

**Tests:** `a_database_from_the_previous_version_opens_with_an_empty_doc_index` y `a_database_from_the_previous_version_keeps_its_projects_indexed` en `crates/clawg-core/src/memory/store/db.rs`, y las filas de V12 y V13 en `published_migration_checksums_are_pinned` (`crates/clawg-core/src/memory/store/migrations.rs`).

Una base migrada hasta V32, con memorias y un índice de docs, MUST abrir con V33 y V34 sin cambiar ninguna fila de `memory`, `project_doc_chunk` ni `project_doc_file`, y sin volver a pasar el modelo ni leer el disco. V33 MUST rehacer `project_doc_fts` sin contenido desde `project_doc_chunk`, con el texto indexado de cada pasaje: ningún valor de `project_doc_fts_content` MUST contener el texto de un pasaje, y cada consulta léxica MUST devolver los mismos pasajes con el mismo `rank` que antes, con el filtro de `project_id`. V34 MUST rehacer `project_doc_vectors` con bloques de 128: cada `rowid` MUST conservar su vector byte a byte y su partición, cada partición MUST tener ⌈vivos / 128⌉ bloques, y cada búsqueda por vector MUST devolver los mismos pasajes a la misma distancia, salvo entre pasajes a la misma distancia exacta, cuyo orden y cuál entra en el corte de `k` pueden cambiar ([`specs/storage`](../storage/spec.md), SC2). Una base nueva MUST declarar las dos tablas igual que una migrada. Un pasaje reindexado o borrado después MUST dejar de encontrarse por una palabra que sólo él tenía.

#### Escenario
- GIVEN una base en V32 con una memoria, una raíz de 3 pasajes y otra de 1.100
- WHEN se abre con la versión actual
- THEN las filas son idénticas, el índice léxico no guarda el texto, la raíz chica tiene un bloque de 128 y la grande nueve, y cinco consultas léxicas y cinco por vector de cada raíz devuelven lo mismo que antes

**Tests:** `the_docs_index_keeps_every_passage_when_its_text_index_drops_its_copy`, `the_docs_text_index_keeps_no_copy_of_the_text`, `the_docs_text_index_finds_the_same_after_dropping_its_copy`, `every_docs_vector_keeps_its_bytes_and_its_project_through_the_new_chunk_size`, `the_docs_vectors_take_chunks_of_the_new_size`, `the_docs_vectors_find_the_same_with_the_new_chunk_size` y `a_new_store_and_a_migrated_one_build_the_docs_index_alike` en `crates/clawg-core/src/memory/store/db.rs`; `a_reindexed_doc_leaves_no_old_word_in_the_text_index`, `a_deleted_doc_leaves_no_word_in_the_text_index` y `a_secret_in_a_doc_never_reaches_the_index` en `project_docs/mod.rs`; las filas de V33 y V34 en `published_migration_checksums_are_pinned`.

## Invariantes

- El daemon no lee el disco de una raíz que el usuario no aceptó, ni para indexar ni para buscar.
- El índice se deriva del disco y se puede borrar y rehacer sin perder nada del usuario.
- Un doc se reemplaza entero o no se toca: ninguna búsqueda ve pasajes de dos versiones del mismo doc.
- El refresco no corre dos veces a la vez para un proyecto. El registro no lo espera; la búsqueda lo espera a lo sumo `REFRESH_GRACE` si lo lanzó ella, o `FIRST_INDEX_WAIT` con el índice vacío, y nunca depende de la petición para terminar.

## Límites conocidos

- La calidad de la búsqueda está medida, no exigida. `rag-eval --real --docs` sobre este repo, con las 40 preguntas del golden de docs y sin el doc que las cita (762 docs, e5-small con pooling mean, Windows, binario debug), da Hit@3 0,10 y MRR@10 0,091 con docs y código juntos: aciertan 4 de 40 en el top 3. Los números y el criterio de acierto están en [`specs/eval`](../eval/spec.md), «Índice de docs» y «`rag-eval --docs`».
- El canal léxico usa la expresión de las memorias: los primeros 16 tokens de la consulta, unidos con OR, palabras vacías incluidas. Se midieron tres alternativas propias de docs y ninguna pasó su puerta: sin palabras vacías ni palabras cortas, los 16 tokens más raros en lugar de los primeros, y el AND de los 3 más raros con vuelta al OR. Tampoco pasó el prefijo `passage: ` para los pasajes de docs, que bajó tres preguntas de código y no movió ninguna de docs. Las preguntas del golden no comparten palabras de contenido con su respuesta, así que una mejora léxica (los identificadores partidos, una ruta como frase) no se puede medir con él ([verify de docs-search-quality](../../changes/archive/2026-10-31-docs-search-quality/verify.md)).
- No hay watcher del filesystem ni herramienta `index_project`: el índice se pone al día cuando un registro que trae `index_docs: true` deja la raíz aceptada (el puente al arrancar, `clawg projects add`) y en la próxima búsqueda pasado el intervalo. Un doc editado aparece en la primera búsqueda pasados los 60 s si su refresco termina dentro de `REFRESH_GRACE`, y si no en la primera después de que termine. `REFRESH_GRACE` sale de la única medición que hay, un reindexado completo en un binario debug (unos 2,9 s por doc); en release no está medido.
- Un doc cuyo vector nunca sirve se vuelve a embeber en cada refresco, a lo sumo uno por minuto y sólo cuando alguien busca: no se recuerda la huella que falló.
- Tras un cambio de modelo los docs se reemplazan de a uno, así que las búsquedas que responden mientras dura el refresco comparan contra vectores de dos modelos; `indexing: true` lo avisa.
- La marca no es un límite contra quien tiene el `token`: cualquier cliente con él puede mandar `index_docs: true` por cualquier raíz, igual que puede registrarla. Lo que cierra es que el modelo, por medio de `project_path`, haga leer al daemon una carpeta que el usuario no eligió.
- `clawg projects add` sólo agrega. No hay `list` ni `remove`, y una raíz aceptada no vuelve a quedar sólo registrada sin editar la base a mano.
- El marcador se busca en la raíz del puente, no en sus antecesores. Un proyecto sin `.git` cuyo manifiesto está más arriba, con el cliente abierto en una subcarpeta, tiene por raíz esa subcarpeta y no se indexa sola; `clawg projects add` la acepta.
- El recorrido no saltea los directorios ocultos ([«Corpus»](#corpus)): una raíz que el usuario agrega a mano, o un proyecto que guarda archivos privados sin ignorarlos, se lee entero.
