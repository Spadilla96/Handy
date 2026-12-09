# Importar audios — diseño

## Intención
Traer audios que ya existen (Teams, notas de voz, móvil…) y que Handy los transcriba igual que una grabación propia, o los procese como reunión (separación por hablantes). Entrada: botón pequeño junto a "Nueva grabación"; al elegir el archivo, un diálogo pregunta si es reunión y muestra sus opciones.

## Objetivos / no-objetivos
- Sí: mp3, m4a/mp4, aac, wav, flac, ogg/vorbis. Un archivo por vez. Resultado en Historial, con los progresos que ya existen.
- No: webm/opus (error claro), ffmpeg, número de hablantes, idioma, importación múltiple.
- Anti-objetivo: que importar rompa o ensucie el Historial (entradas borradas por la limpieza, orden roto).

## Approaches
1. **Decodificar en Rust con symphonia (elegido por el usuario).** Sin peso extra; reutiliza toda la tubería (WAV 16 kHz mono en `recordings/`).
2. ffmpeg empaquetado: cualquier formato, +~80 MB y mantenimiento de CI.
3. symphonia + ffmpeg del PATH: más superficie de prueba para poco beneficio.

## Decisiones
- Usuario: opciones de reunión = título, modelo, mejorar audio (activado por defecto).
- Usuario: formatos vía symphonia, sin ffmpeg.
- Mía: fecha de la entrada = **ahora** (no la del archivo): la limpieza del historial conserva por `timestamp` y la lista pagina por `id`; una fecha antigua haría que la entrada se borrara o quedara desordenada. Título = nombre del archivo sin extensión.
- Mía: no-reunión → modelo actual, sin mejora (se puede re-transcribir con opciones después).
- Mía: tras importar, se abre el Historial con la entrada nueva seleccionada.

## Cómo
Rust decodifica → mono → 16 kHz (`FrameResampler`) → `save_wav_file` → entrada de historial con texto vacío. Luego el frontend lanza `retry_history_entry_transcription` (normal) o un nuevo `diarize_history_entry_with_options` (reunión).
