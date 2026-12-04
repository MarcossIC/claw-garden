# review-fallback — Plan

Corre en: local · Necesita a la persona: para aprobar este plan y para una prueba con el CLI de Cursor real

## Problema

`clawg review` corre un solo modelo (`prefs::resolve`, `crates/clawg-cli/src/review/prefs.rs:115`). Si Cursor responde que se llegó al límite de uso, la sesión cierra como `error` y la revisión termina ahí (`run`, `crates/clawg-cli/src/review.rs:395-415`).

Cursor da el uso en dos grupos: sus modelos (Grok y Composer) y los demás. El 2026-11-30, con el límite agotado, `gemini-4-carbon-high` y `auto` fallaron con `ActionRequiredError: Your team has reached its usage limit`, y `grok-4.7-high` y `composer-2.5` respondieron. Desde el 2026-11-29, `clawg metrics sessions --with-reviews` cuenta 13 corridas seguidas en `error` con 0 tokens; el texto del límite se leyó en una.

## Objetivo y fuera de alcance

Sirve al objetivo 4: que la revisión siga cuando se agota un grupo, sea cual sea el modelo elegido.

Fuera de alcance:

- `review.json`, la preferencia `review-model` y su valor no cambian.
- No se guarda qué grupo está agotado: cada corrida prueba primero el modelo elegido.
- No hay una preferencia nueva para elegir el respaldo.
- Cualquier otro error del CLI termina como hoy.

## Hecho

- H1. Dado un id de modelo con la palabra `grok` o `composer` entre sus guiones, cuando se pide su grupo, entonces MUST ser el de Cursor → `review/fallback.rs::tests::grok_and_composer_are_one_group`
- H2. Dado cualquier otro id, `auto` incluido, entonces su grupo MUST ser el otro → `review/fallback.rs::tests::any_other_model_is_the_other_group`
- H3. Dado un modelo del otro grupo, entonces su respaldo MUST ser `grok-4.7-high` → `review/fallback.rs::tests::an_external_model_falls_back_to_grok`
- H4. Dado un modelo del grupo de Cursor, entonces su respaldo MUST ser `gpt-5.3-codex-high` (`DEFAULT_MODEL`, `prefs.rs:17`) → `review/fallback.rs::tests::a_cursor_model_falls_back_to_the_default`
- H5. Dado un texto con `usage limit`, sin importar mayúsculas, entonces MUST leerse como límite alcanzado; otro texto MUST NOT → `review/fallback.rs::tests::only_the_usage_limit_is_read_as_one`
- H6. Dada una corrida que falla por el límite, cuando el respaldo responde, entonces MUST salir con 0 e imprimir el informe del respaldo → `tests/binary.rs::a_review_at_its_limit_runs_the_other_groups_model`
- H7. Dada esa corrida, entonces la sesión del primer intento MUST quedar `error` con su modelo → `tests/binary.rs::a_review_at_its_limit_records_the_failed_try`
- H8. Dada esa corrida, entonces la sesión del respaldo MUST quedar `completed` con su modelo y sus tokens → `tests/binary.rs::a_review_at_its_limit_records_the_fallback`
- H9. Dada esa corrida, entonces stderr MUST nombrar el modelo agotado y el que se usó → `tests/binary.rs::a_review_at_its_limit_says_which_model_it_used`
- H10. Dados los dos modelos en el límite, entonces MUST salir con 1 sin un tercer intento → `tests/binary.rs::a_review_with_both_groups_at_their_limit_stops`
- H11. Dado un error que no es el límite, entonces MUST NOT haber segundo intento → `tests/binary.rs::a_review_that_fails_for_another_reason_is_not_retried`
- H12. Dado `--resume` y el límite, entonces el respaldo MUST empezar una sesión nueva, sin `--resume` → `tests/binary.rs::a_resumed_review_at_its_limit_starts_a_new_session`
- H13. Dado `--model` y el límite, entonces MUST usarse el respaldo igual → `tests/binary.rs::a_review_with_a_model_flag_falls_back_too`
- No cambia nada fuera de `crates/clawg-cli/src/review.rs`, `crates/clawg-cli/src/review/`, `crates/clawg-cli/tests/binary.rs`, `openspec/specs/review/spec.md`, `docs/reference/commands.md`, el `review-model` de `openspec/ideas.md`, `openspec/ROADMAP.md` y la versión.
- No se afloja ni se borra ningún test existente.

## Decisión

| Enfoque | A favor | En contra |
|---|---|---|
| **El respaldo sale del grupo contrario (elegido)** | Sirve a quien elige Grok y a quien elige otro | El grupo se deduce del nombre |
| Grok fijo para todos | Más simple | No sirve a quien agotó Grok |
| Una lista que elige el usuario | Más libre | Una clave nueva en `review.json` la rechaza un clawg anterior (`deny_unknown_fields`, `prefs.rs:46`) |

Recordar el límite ahorraría el intento fallido (13 s en una corrida medida), pero guardaría un dato que queda viejo si el límite sube.

## Pasos

1. Tests de H1 a H5 → `review/fallback.rs`: grupo, respaldo y lectura del límite, puros.
2. Tests de H6 a H13 → `run` hace un segundo intento con el respaldo, y dice por qué en stderr.
3. `openspec/specs/review/spec.md` (RV3, RV4 y límites conocidos) y `docs/reference/commands.md`.

## Registro

- Plan aprobado por la persona el 2026-12-04.
- Los pasos 1 y 2 van en un solo commit: `review/fallback.rs` sin el uso de `run` sería código muerto fuera de los tests, y un aviso del compilador es un error.
- El límite se lee en el stderr del CLI o en un informe marcado `is_error`, porque su texto no está documentado y no se sabe por cuál de los dos sale. Un informe sin `is_error` no cuenta: una revisión terminada puede citar la frase (`a_finished_review_that_quotes_the_limit_is_not_retried`).
- Una corrida en el límite que no llegó a escribir `init` también pasa al respaldo; no deja sesión que cerrar.
- Del primer intento no se imprime nada en stdout: su sesión se cierra `error` y sólo la línea de stderr de H9 lo nombra. El informe y la línea de resumen son los del respaldo.
- Se sumó `the_fallback_line_names_both_models_in_both_languages`, que fija la oración de H9 en los dos idiomas.
- Los tests de H6 a H13 usan `fake_cursor_runs`, un CLI de prueba que responde cada corrida con la siguiente de una lista, en `sh` y en `cmd`.
- Archivado el 2026-12-04 sin la revisión con el CLI de Cursor real: la versión instalada no trae el respaldo, y probarlo pide publicar primero. La prueba queda bajo «Pendiente después de publicar».

## Verificación

### Lo que se corrió

- En Linux, `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings`, sobre `675fa0a`: salida 0 los dos. Sin acceso a `cdn.pyke.io`, `ort-sys` se enlazó contra la `libonnxruntime` 1.24.2 de la rueda de PyPI con `ORT_LIB_LOCATION` y `ORT_PREFER_DYNAMIC_LINK`.
- Después de los arreglos de la revisión: `cargo test -p clawg-cli --lib review`, `cargo test -p clawg-cli --test integration review` y `cargo clippy -p clawg-cli --all-targets -- -D warnings`, sin fallos.
- Mutación: con `Ran::failed_at_limit` forzado a `false` fallan los tests de H6 a H10, H12 y H13; sin leer el stderr falla `a_review_whose_cli_says_the_limit_only_on_stderr_falls_back`.
- La rama de Windows de `fake_cursor_runs` no corrió acá: la corre el CI de Windows.

### Revisión

Sin el CLI de Cursor en la nube, revisó `change-reviewer` en lugar de `clawg review`.

| Hallazgo | Ronda | Qué se hizo |
|---|---|---|
| C1: el test de H7 pasaba sin el cambio | 1 | ahora afirma las dos corridas y los tokens de la sesión agotada; falla con la mutación |
| Un informe terminado que cita `usage limit` se reintentaba | 1 | el informe cuenta sólo con `is_error`; `a_finished_review_that_quotes_the_limit_is_not_retried` |
| `"error"` y `"completed"` sueltos | 1 | `STATUS_ERROR` y `STATUS_COMPLETED` |
| `CURSOR_FALLBACK`, `Group` y `group` públicos sin uso afuera | 1 | privados |
| La subsección del límite quedaba antes de la línea de tests de RV3 | 1 | movida, con su propia línea de tests |
| Un `--resume` después del respaldo vuelve al modelo elegido | 1 | límite conocido en `specs/review` |
| El mensaje de un commit nombra una fase del flujo | 1 | no se reescribe la historia; los commits siguientes no lo hacen |
| Ningún test leía el límite sólo en stderr | 2 | `a_review_whose_cli_says_the_limit_only_on_stderr_falls_back`, sin línea `init` |

La ronda 2 terminó en `WARNINGS`, con ese último hallazgo, arreglado después.

### Pendiente después de publicar

La versión instalada es anterior al respaldo, que sale en 0.102.0. Por eso la prueba con el CLI de Cursor real espera a que se publique y se instale:

- Una revisión real con el grupo externo agotado. El caso contrario, Grok agotado, no se puede probar hasta que pase.
- Por dónde sale el texto del límite en el CLI real, el informe o el stderr: el código lee los dos.
