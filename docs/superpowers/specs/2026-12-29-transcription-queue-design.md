# Cola de transcripciones

**Por qué:** Handy procesaba un solo trabajo a la vez. Con una reunión en curso no se podía marcar otra, y una grabación marcada como reunión daba error al terminar.

**Objetivo:** ir marcando grabaciones sin esperar; se procesan solas, de una en una y en orden de llegada.

**Fuera de alcance:** reordenar la cola, procesar en paralelo, pasar el dictado normal por la cola.

**Enfoques**

- **Cola en el backend, guardada en `meetings.db` (aprobado):** sobrevive a cerrar Handy y cubre las grabaciones que terminan con la ventana cerrada.
- Cola en la ventana: se pierde al cerrarla y no cubre esas grabaciones.
- Cola en memoria: se pierde al cerrar Handy.

**Diseño**

1. Entran las reuniones (Historial, grabaciones marcadas, importados) y las re-transcripciones, de reuniones y normales.
2. Al abrir Handy la cola sigue; el trabajo que quedó a medias empieza de nuevo. Si uno se corta 3 veces sin que Handy se cierre bien se da por fallido, para que no cierre Handy una y otra vez.
3. Una reunión en espera guarda su propia copia del audio. La limpieza automática no borra grabaciones ni audios de reuniones que estén en cola.
4. Un fallo avisa y deja paso al siguiente. La grabación de una reunión fallida queda guardada (estrella) en el Historial, aunque se hubiera borrado de ahí.
5. La misma grabación no entra dos veces para el mismo trabajo.
6. Reuniones muestra "En cola (n)" con ✕ por elemento. Historial muestra "En cola (n.º k)" y permite quitarlo.
7. Cambiar el título de una grabación en cola cambia el de la reunión.
8. El dictado comparte el motor con la cola y va primero: espera al fragmento en curso (hasta 60 s de audio) y usa el modelo que esté cargado.
9. Borrar una reunión o su audio, o una entrada del Historial, quita sus re-transcripciones en espera.
