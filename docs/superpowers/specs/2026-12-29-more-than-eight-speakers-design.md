# Reuniones con más de 8 hablantes

**Por qué:** Nemotron-3-Diarization tiene 8 salidas; la novena voz se reparte entre las demás. En "Comité CKD" (29-dic, 70 min) había 12 voces y Handy mostraba 8.

**Objetivo:** separar a todas las personas en reuniones grandes sin cambiar el resultado de las pequeñas.

**Enfoques**

- **Por tramos + unión por voz (elegido por Sebastián):** reutiliza el diarizador y el modelo de voces.
- Otro diarizador por agrupación (pyannote, sherpa-onnx): sin tope, pero es otra integración y no se sabe su velocidad en este PC.

**Diseño**

1. La reunión se procesa como siempre. Solo si salen 8 hablantes se repite por tramos.
2. Tramos de 8 min. Un resto de menos de 2 min se suma al tramo anterior.
3. Se unen las voces con parecido ≥ 0,60; dentro de un mismo tramo, ≥ 0,70 (duplicados del diarizador).
4. Voces con menos de 8 s: van a la más parecida (≥ 0,50) o quedan como hablante aparte.
5. Si algo falla o falta el modelo de voces, queda el resultado de la primera pasada. Cancelar funciona también durante los tramos.
6. "Re-transcribir" usa el mismo camino. Colores distintos hasta 16 hablantes.

**Límites:** 8 personas por tramo; quien habla muy poco puede quedar duplicado.

**Medido:** reunión combinada de 48 min y 13 personas: un grupo principal por persona y 6 restos; 108 s frente a 107 s de una pasada. El resultado no cambia entre los umbrales 0,60 y 0,65.
