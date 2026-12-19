use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ratatui::layout::{Position, Rect};
use ratatui::widgets::ListState;
use unicode_width::UnicodeWidthChar;

use crate::config;
use crate::database;
use crate::teclas;
use crate::tree::{
    self,
    NodoArbol,
    Nota,
    NotasReasignadas,
};

#[derive(Clone, Copy, PartialEq)]
pub enum PanelActivo {
    Estructura,
    Notas,
    VistaNota,
}

// ======================================================
// Formulario de rama: la misma ventana sirve para
// añadir una rama (tecla Ins, cuelga de la rama
// seleccionada) y para editar el icono y el nombre de
// la rama seleccionada (Ctrl + r).
// ======================================================

//
// Campo con el foco. Tab (o Shift + Tab) pasa de uno a otro;
// Enter guarda y Esc cancela (sin botones: las teclas
// van en la línea inferior).
//
#[derive(Clone, Copy, PartialEq)]
pub enum CampoRama {
    Icono,
    Nombre,
}

pub enum ModoRama {
    Nueva {
        id_padre: i64,
    },
    Editar {
        id_arbol: i64,
    },
}

pub struct FormularioRama {
    pub modo: ModoRama,
    pub icono: CampoTexto,
    pub nombre: CampoTexto,
    pub campo: CampoRama,
}

// Límites de lo que se puede escribir en cada campo.
const FORMULARIO_RAMA_MAX_ICONO: usize = 8;
const FORMULARIO_RAMA_MAX_NOMBRE: usize = 100;

impl FormularioRama {

    pub fn siguiente(&mut self) {
        self.campo = match self.campo {
            CampoRama::Icono => CampoRama::Nombre,
            CampoRama::Nombre => CampoRama::Icono,
        };
    }

    pub fn anterior(&mut self) {
        self.siguiente();
    }

    //
    // Aplica `accion` al campo de texto con el foco.
    //
    pub fn editar(&mut self, accion: impl FnOnce(&mut CampoTexto)) {
        match self.campo {
            CampoRama::Icono => accion(&mut self.icono),
            CampoRama::Nombre => accion(&mut self.nombre),
        }
    }

    pub fn izquierda(&mut self, extender: bool) {
        self.editar(|c| {
            c.preparar_movimiento(extender);
            c.izquierda();
        });
    }

    pub fn derecha(&mut self, extender: bool) {
        self.editar(|c| {
            c.preparar_movimiento(extender);
            c.derecha();
        });
    }

    //
    // Con `sobrescribir` (Ins, App.sobrescribir) el
    // carácter sustituye al que hay bajo el cursor.
    //
    pub fn escribir(&mut self, c: char, sobrescribir: bool) {
        match self.campo {

            //
            // En el icono solo valen "U", "+" y dígitos
            // hexadecimales.
            //
            CampoRama::Icono => {
                if c.is_ascii_hexdigit()
                    || matches!(c, 'u' | 'U' | '+')
                {
                    self.icono.insertar(c.to_ascii_uppercase(), sobrescribir);
                }
            }

            CampoRama::Nombre => {
                if !c.is_control() {
                    self.nombre.insertar(c, sobrescribir);
                }
            }

        }
    }
}

// ======================================================
// Deshacer (Ctrl + z) en los campos de una línea y en el
// texto de la nota: antes de cada cambio se guarda cómo
// estaba (texto y cursor). Las letras seguidas forman un
// solo paso hasta un espacio, un movimiento del cursor u
// otro tipo de cambio; lo mismo los borrados seguidos con
// Retroceso o Supr. Pegar, cortar, Enter o escribir sobre
// una selección son un paso cada uno. Se guardan como
// mucho DESHACER_MAX_PASOS; el historial se pierde al
// cerrar la ventana. Sin rehacer.
// ======================================================

const DESHACER_MAX_PASOS: usize = 200;

#[derive(Clone, Copy, PartialEq)]
enum Cambio {
    Escribir,
    Borrar,
    Otro,
}

struct Historial<T> {
    pasos: Vec<T>,
    //
    // Tipo del último cambio, para agrupar los seguidos.
    // None tras un movimiento, un espacio o deshacer.
    //
    ultimo: Option<Cambio>,
}

impl<T: PartialEq> Historial<T> {

    fn new() -> Self {
        Self { pasos: Vec::new(), ultimo: None }
    }

    //
    // Después de un cambio: guarda `antes` salvo que no
    // haya cambiado nada o que siga un grupo (`agrupar` y
    // mismo tipo de cambio que el anterior).
    //
    fn registrar(&mut self, antes: T, despues: &T, cambio: Cambio, agrupar: bool) {
        if antes == *despues {
            return;
        }

        let sigue_grupo = agrupar
            && cambio != Cambio::Otro
            && self.ultimo == Some(cambio);

        if !sigue_grupo {
            self.pasos.push(antes);

            if self.pasos.len() > DESHACER_MAX_PASOS {
                self.pasos.remove(0);
            }
        }

        self.ultimo = Some(cambio);
    }

    fn cortar_grupo(&mut self) {
        self.ultimo = None;
    }

    fn deshacer(&mut self) -> Option<T> {
        self.ultimo = None;
        self.pasos.pop()
    }
}

// ======================================================
// Campo de texto de una línea con cursor. El cursor es
// una posición en caracteres (no en bytes) entre 0 y el
// número de caracteres del texto.
//
// Shift con ← → Inicio Fin selecciona: la selección va
// de `ancla` al cursor. Escribir, Retroceso o Supr con
// selección la sustituyen o la borran; Ctrl + c / x / v
// copian, cortan y pegan (App::copiar_campo,
// App::pegar_campo).
// ======================================================

pub struct CampoTexto {
    pub texto: String,
    pub cursor: usize,
    maximo: usize,
    //
    // Principio de la selección (el otro extremo es el
    // cursor). None sin selección.
    //
    ancla: Option<usize>,
    //
    // Ctrl + z: texto y cursor antes de cada cambio.
    //
    historial: Historial<(String, usize)>,
}

impl CampoTexto {

    pub fn new(texto: &str, maximo: usize) -> Self {
        let mut campo = Self {
            texto: texto.to_string(),
            cursor: texto.chars().count(),
            maximo,
            ancla: None,
            historial: Historial::new(),
        };

        campo.ajustar_cursor();
        campo
    }

    //
    // Última posición a la que puede ir el cursor: detrás
    // del texto o, con el campo lleno, sobre el último
    // carácter (para no quedarse fuera del campo, sobre el
    // "]" de cierre). Seleccionando (con Shift) puede ir
    // detrás del último, para seleccionarlo también.
    //
    fn tope(&self) -> usize {
        let largo = self.largo();

        if self.ancla.is_none() && self.maximo > 0 && largo >= self.maximo {
            largo - 1
        } else {
            largo
        }
    }

    fn ajustar_cursor(&mut self) {
        self.cursor = self.cursor.min(self.tope());
    }

    // Largo máximo del texto (en caracteres).
    pub fn maximo(&self) -> usize {
        self.maximo
    }

    fn estado(&self) -> (String, usize) {
        (self.texto.clone(), self.cursor)
    }

    //
    // Aplica `accion` y la guarda en el historial.
    //
    fn cambiar(&mut self, cambio: Cambio, accion: impl FnOnce(&mut Self)) {
        let agrupar = self.seleccion().is_none();
        let antes = self.estado();

        accion(self);
        self.ajustar_cursor();

        let despues = self.estado();
        self.historial.registrar(antes, &despues, cambio, agrupar);
    }

    // Ctrl + z: vuelve al estado anterior al último cambio.
    pub fn deshacer(&mut self) {
        if let Some((texto, cursor)) = self.historial.deshacer() {
            self.texto = texto;
            self.cursor = cursor;
            self.ancla = None;
            self.ajustar_cursor();
        }
    }

    pub fn insertar(&mut self, c: char, sobrescribir: bool) {
        self.cambiar(Cambio::Escribir, |campo| campo.insertar_sin_historial(c, sobrescribir));

        if c.is_whitespace() {
            self.historial.cortar_grupo();
        }
    }

    pub fn borrar_atras(&mut self) {
        self.cambiar(Cambio::Borrar, Self::borrar_atras_sin_historial);
    }

    pub fn suprimir(&mut self) {
        self.cambiar(Cambio::Borrar, Self::suprimir_sin_historial);
    }

    pub fn pegar(&mut self, texto: &str, admitir: impl Fn(char) -> Option<char>) {
        self.cambiar(Cambio::Otro, |campo| campo.pegar_sin_historial(texto, admitir));
    }

    // Ctrl + x, una vez copiada la selección.
    pub fn cortar(&mut self) {
        self.cambiar(Cambio::Otro, |campo| {
            campo.borrar_seleccion();
        });
    }

    fn largo(&self) -> usize {
        self.texto.chars().count()
    }

    // Posición en bytes del carácter número `posicion`.
    fn byte(&self, posicion: usize) -> usize {
        self.texto
            .char_indices()
            .nth(posicion)
            .map(|(i, _)| i)
            .unwrap_or(self.texto.len())
    }

    //
    // Con `sobrescribir` cambia el carácter bajo el
    // cursor; al final del texto se añade, como al
    // insertar (sin pasar de `maximo`). Con el campo
    // lleno, en el último carácter (donde se queda el
    // cursor, ver tope) se sobrescribe siempre.
    //
    fn insertar_sin_historial(&mut self, c: char, sobrescribir: bool) {
        //
        // Con selección, el carácter la sustituye.
        //
        if self.borrar_seleccion() {
            if self.largo() < self.maximo {
                let i = self.byte(self.cursor);
                self.texto.insert(i, c);
                self.cursor += 1;
            }
            return;
        }

        let lleno = self.largo() >= self.maximo;

        if lleno && self.maximo > 0 && self.cursor >= self.largo() {
            self.cursor = self.largo() - 1;
        }

        let ultimo = lleno && self.cursor + 1 == self.largo();

        if (sobrescribir || ultimo) && self.cursor < self.largo() {
            let i = self.byte(self.cursor);
            self.texto.remove(i);
            self.texto.insert(i, c);
            self.cursor += 1;
        } else if self.largo() < self.maximo {
            let i = self.byte(self.cursor);
            self.texto.insert(i, c);
            self.cursor += 1;
        }
    }

    // Retroceso: borra el carácter anterior al cursor (o
    // la selección).
    fn borrar_atras_sin_historial(&mut self) {
        if self.borrar_seleccion() {
            return;
        }

        if self.cursor > 0 {
            self.cursor -= 1;
            let i = self.byte(self.cursor);
            self.texto.remove(i);
        }
    }

    // Supr: borra el carácter que hay bajo el cursor (o
    // la selección).
    fn suprimir_sin_historial(&mut self) {
        if self.borrar_seleccion() {
            return;
        }

        if self.cursor < self.largo() {
            let i = self.byte(self.cursor);
            self.texto.remove(i);
        }
    }

    pub fn izquierda(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn derecha(&mut self) {
        self.cursor = (self.cursor + 1).min(self.tope());
    }

    pub fn inicio(&mut self) {
        self.cursor = 0;
    }

    pub fn fin(&mut self) {
        self.cursor = self.tope();
    }

    //
    // Antes de mover el cursor: con `extender` (Shift) la
    // selección empieza (o sigue) donde está el cursor;
    // sin él, se quita.
    //
    // Selecciona todo el texto, con el cursor al final.
    pub fn seleccionar_todo(&mut self) {
        self.historial.cortar_grupo();
        self.ancla = Some(0);
        self.cursor = self.largo();
    }

    pub fn preparar_movimiento(&mut self, extender: bool) {
        self.historial.cortar_grupo();

        if extender {
            self.ancla.get_or_insert(self.cursor);
        } else {
            self.ancla = None;
            self.ajustar_cursor();
        }
    }

    //
    // Selección como (inicio, fin) en caracteres, fin
    // excluido. None si no hay o está vacía.
    //
    pub fn seleccion(&self) -> Option<(usize, usize)> {
        let ancla = self.ancla?;

        if ancla == self.cursor {
            return None;
        }

        Some((ancla.min(self.cursor), ancla.max(self.cursor)))
    }

    pub fn texto_seleccionado(&self) -> Option<String> {
        let (desde, hasta) = self.seleccion()?;

        Some(self.texto.chars().skip(desde).take(hasta - desde).collect())
    }

    //
    // Borra la selección y deja el cursor donde empezaba.
    // false si no había selección.
    //
    fn borrar_seleccion(&mut self) -> bool {
        let Some((desde, hasta)) = self.seleccion() else {
            self.ancla = None;
            return false;
        };

        let (i, j) = (self.byte(desde), self.byte(hasta));
        self.texto.replace_range(i..j, "");
        self.cursor = desde;
        self.ancla = None;
        true
    }

    //
    // Ctrl + v: pega `texto` en el cursor (sustituyendo la
    // selección). Los saltos de línea y tabuladores pasan
    // a espacios, el resto de caracteres de control se
    // quitan, solo entran los que deja `admitir` y no se
    // pasa de `maximo`.
    //
    fn pegar_sin_historial(&mut self, texto: &str, admitir: impl Fn(char) -> Option<char>) {
        self.borrar_seleccion();

        let texto = texto.replace("\r\n", " ");

        for c in texto.chars() {
            let c = if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c };

            if c.is_control() {
                continue;
            }

            let Some(c) = admitir(c) else {
                continue;
            };

            if self.largo() >= self.maximo {
                break;
            }

            let i = self.byte(self.cursor);
            self.texto.insert(i, c);
            self.cursor += 1;
        }
    }
}

// ======================================================
// Texto de varias líneas con cursor (el texto de una
// nota). `lineas` son las líneas reales (separadas por
// Enter); al dibujarlas se parten en filas del ancho del
// panel, cortando por el último espacio si se puede. El
// cursor (`linea`, `columna`) cuenta caracteres, no
// bytes. `ancho`, `alto` y `desplazamiento` (primera
// fila visible) los actualiza el dibujo.
// ======================================================

pub struct AreaTexto {
    pub lineas: Vec<String>,
    pub linea: usize,
    pub columna: usize,
    //
    // Selección (Shift + teclas de movimiento): va desde
    // `ancla` hasta el cursor. None sin selección.
    //
    pub ancla: Option<(usize, usize)>,
    pub ancho: usize,
    pub alto: usize,
    pub desplazamiento: usize,
    //
    // Si el dibujo debe mantener el cursor a la vista. La
    // rueda del ratón lo pone a false (se mira el texto
    // sin mover el cursor) y cualquier tecla, a true.
    //
    pub seguir_cursor: bool,
    //
    // Ctrl + z: líneas y cursor antes de cada cambio.
    //
    historial: Historial<(Vec<String>, usize, usize)>,
}

//
// Fila de pantalla: parte de la línea `linea` que va del
// carácter `inicio` hasta antes de `fin`.
//
#[derive(Clone, Copy)]
pub struct FilaTexto {
    pub linea: usize,
    pub inicio: usize,
    pub fin: usize,
}

// ======================================================
// Parte `lineas` en filas de pantalla de `ancho`
// columnas, cortando por el último espacio si se puede.
// Una línea vacía ocupa una fila. La usan el editor de
// la nota y "Vista de la Nota", para que partan igual.
// ======================================================

pub fn partir_en_filas(lineas: &[String], ancho: usize) -> Vec<FilaTexto> {
    let ancho = ancho.max(1);
    let mut filas = Vec::new();

    for (linea, texto) in lineas.iter().enumerate() {
        let caracteres: Vec<char> = texto.chars().collect();
        let total = caracteres.len();
        let mut inicio = 0;

        if total == 0 {
            filas.push(FilaTexto { linea, inicio: 0, fin: 0 });
            continue;
        }

        while inicio < total {
            let mut usado = 0;
            let mut fin = inicio;

            while fin < total {
                let c = caracteres[fin].width().unwrap_or(0);

                if usado + c > ancho {
                    break;
                }

                usado += c;
                fin += 1;
            }

            //
            // Un carácter más ancho que la fila: va
            // solo, para no quedarse atascado.
            //
            if fin == inicio {
                fin = inicio + 1;
            }

            //
            // Si la línea sigue, se corta por el último
            // espacio de la fila (que se queda en ella).
            //
            if fin < total {
                if let Some(espacio) = (inicio..fin)
                    .rev()
                    .find(|&i| caracteres[i] == ' ')
                {
                    if espacio + 1 > inicio {
                        fin = espacio + 1;
                    }
                }
            }

            filas.push(FilaTexto { linea, inicio, fin });
            inicio = fin;
        }
    }

    filas
}

impl AreaTexto {

    pub fn new() -> Self {
        Self::desde("")
    }

    //
    // Con el texto de una nota ya escrita; el cursor al
    // principio.
    //
    pub fn desde(texto: &str) -> Self {
        Self {
            lineas: texto.split('\n').map(str::to_string).collect(),
            linea: 0,
            columna: 0,
            ancla: None,
            ancho: 1,
            alto: 1,
            desplazamiento: 0,
            seguir_cursor: true,
            historial: Historial::new(),
        }
    }

    fn estado(&self) -> (Vec<String>, usize, usize) {
        (self.lineas.clone(), self.linea, self.columna)
    }

    //
    // Aplica `accion` y la guarda en el historial.
    //
    fn cambiar(&mut self, cambio: Cambio, accion: impl FnOnce(&mut Self)) {
        let agrupar = self.seleccion().is_none();
        let antes = self.estado();

        accion(self);

        let despues = self.estado();
        self.historial.registrar(antes, &despues, cambio, agrupar);
    }

    // Ctrl + z: vuelve al estado anterior al último cambio.
    pub fn deshacer(&mut self) {
        if let Some((lineas, linea, columna)) = self.historial.deshacer() {
            self.lineas = lineas;
            self.linea = linea;
            self.columna = columna;
            self.ancla = None;
        }
    }

    pub fn escribir(&mut self, c: char, sobrescribir: bool) {
        self.cambiar(Cambio::Escribir, |area| area.escribir_sin_historial(c, sobrescribir));

        if c.is_whitespace() {
            self.historial.cortar_grupo();
        }
    }

    pub fn nueva_linea(&mut self) {
        self.cambiar(Cambio::Otro, Self::nueva_linea_sin_historial);
    }

    pub fn borrar_atras(&mut self) {
        self.cambiar(Cambio::Borrar, Self::borrar_atras_sin_historial);
    }

    pub fn suprimir(&mut self) {
        self.cambiar(Cambio::Borrar, Self::suprimir_sin_historial);
    }

    pub fn insertar_texto(&mut self, texto: &str) {
        self.cambiar(Cambio::Otro, |area| area.insertar_texto_sin_historial(texto));
    }

    // Ctrl + x, una vez copiada la selección.
    pub fn cortar(&mut self) {
        self.cambiar(Cambio::Otro, |area| {
            area.borrar_seleccion();
        });
    }

    // Texto completo, con las líneas separadas por "\n".
    pub fn texto(&self) -> String {
        self.lineas.join("\n")
    }

    fn caracteres(&self, linea: usize) -> Vec<char> {
        self.lineas[linea].chars().collect()
    }

    fn largo(&self, linea: usize) -> usize {
        self.lineas[linea].chars().count()
    }

    fn byte(&self, linea: usize, posicion: usize) -> usize {
        self.lineas[linea]
            .char_indices()
            .nth(posicion)
            .map(|(i, _)| i)
            .unwrap_or(self.lineas[linea].len())
    }

    //
    // Filas de pantalla de todo el texto con `ancho`
    // columnas (ver partir_en_filas).
    //
    pub fn filas(&self, ancho: usize) -> Vec<FilaTexto> {
        partir_en_filas(&self.lineas, ancho)
    }

    //
    // Fila de pantalla y columna (en columnas de pantalla)
    // del cursor. Si el cursor está al final de una fila
    // llena, pasa al principio de la fila siguiente.
    //
    pub fn posicion_cursor(&self, filas: &[FilaTexto]) -> (usize, usize) {
        let caracteres = self.caracteres(self.linea);

        let indice = filas
            .iter()
            .position(|f| {
                f.linea == self.linea
                    && (self.columna < f.fin
                        || filas
                            .iter()
                            .rfind(|g| g.linea == self.linea)
                            .is_some_and(|g| g.inicio == f.inicio))
            })
            .unwrap_or(0);

        let fila = filas[indice];

        let x: usize = caracteres[fila.inicio..self.columna.max(fila.inicio)]
            .iter()
            .map(|c| c.width().unwrap_or(0))
            .sum();

        if x >= self.ancho {
            (indice + 1, 0)
        } else {
            (indice, x)
        }
    }

    //
    // Deja el cursor en la fila de pantalla `indice`, lo
    // más cerca posible de la columna `x`.
    //
    fn ir_a_fila(&mut self, filas: &[FilaTexto], indice: usize, x: usize) {
        let fila = filas[indice];
        let caracteres = self.caracteres(fila.linea);

        //
        // En una fila que no es la última de su línea el
        // cursor no puede quedar en `fin` (sería la fila
        // siguiente).
        //
        let ultima = filas
            .get(indice + 1)
            .is_none_or(|g| g.linea != fila.linea);

        let maximo = if ultima || fila.fin == fila.inicio {
            fila.fin
        } else {
            fila.fin - 1
        };

        let mut columna = fila.inicio;
        let mut usado = 0;

        while columna < maximo {
            let c = caracteres[columna].width().unwrap_or(0);

            if usado + c > x {
                break;
            }

            usado += c;
            columna += 1;
        }

        self.linea = fila.linea;
        self.columna = columna;
    }

    //
    // Principio y final de la selección (en ese orden), o
    // None si no hay o está vacía.
    //
    pub fn seleccion(&self) -> Option<((usize, usize), (usize, usize))> {
        let ancla = self.ancla?;
        let cursor = (self.linea, self.columna);

        if ancla == cursor {
            return None;
        }

        Some((ancla.min(cursor), ancla.max(cursor)))
    }

    //
    // Antes de mover el cursor: con Shift empieza o sigue
    // la selección; sin Shift la quita.
    //
    pub fn preparar_movimiento(&mut self, extender: bool) {
        self.historial.cortar_grupo();

        if extender {
            if self.ancla.is_none() {
                self.ancla = Some((self.linea, self.columna));
            }
        } else {
            self.ancla = None;
        }
    }

    pub fn texto_seleccionado(&self) -> Option<String> {
        let ((l1, c1), (l2, c2)) = self.seleccion()?;

        if l1 == l2 {
            return Some(self.lineas[l1].chars().skip(c1).take(c2 - c1).collect());
        }

        let mut partes = vec![self.lineas[l1].chars().skip(c1).collect::<String>()];

        partes.extend(self.lineas[l1 + 1..l2].iter().cloned());
        partes.push(self.lineas[l2].chars().take(c2).collect());

        Some(partes.join("\n"))
    }

    //
    // Borra el texto seleccionado y deja el cursor donde
    // empezaba. Devuelve false si no había selección.
    //
    fn borrar_seleccion(&mut self) -> bool {
        let Some(((l1, c1), (l2, c2))) = self.seleccion() else {
            self.ancla = None;
            return false;
        };

        let final_l2: String = self.lineas[l2].chars().skip(c2).collect();
        let inicio = self.byte(l1, c1);

        self.lineas[l1].truncate(inicio);
        self.lineas[l1].push_str(&final_l2);
        self.lineas.drain(l1 + 1..=l2);

        self.linea = l1;
        self.columna = c1;
        self.ancla = None;

        true
    }

    //
    // Pega `texto` en el cursor (cambiando la selección,
    // si la hay). Los "\r" se quitan y cada tabulador
    // pasa a cuatro espacios.
    //
    fn insertar_texto_sin_historial(&mut self, texto: &str) {
        self.borrar_seleccion();

        let limpio = texto.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");

        for c in limpio.chars() {
            if c == '\n' {
                self.nueva_linea_sin_historial();
            } else if !c.is_control() {
                self.insertar(c);
            }
        }
    }

    fn insertar(&mut self, c: char) {
        self.borrar_seleccion();
        let i = self.byte(self.linea, self.columna);
        self.lineas[self.linea].insert(i, c);
        self.columna += 1;
    }

    //
    // Tecla de un carácter. Con `sobrescribir` cambia el
    // carácter bajo el cursor; al final de la línea se
    // añade (no se come el salto de línea). Si hay
    // selección, se cambia por el carácter, como al
    // insertar. Pegar (insertar_texto) siempre inserta.
    //
    fn escribir_sin_historial(&mut self, c: char, sobrescribir: bool) {
        if self.borrar_seleccion() || !sobrescribir
            || self.columna >= self.largo(self.linea)
        {
            self.insertar(c);
            return;
        }

        let i = self.byte(self.linea, self.columna);
        self.lineas[self.linea].remove(i);
        self.lineas[self.linea].insert(i, c);
        self.columna += 1;
    }

    // Enter: parte la línea en el cursor.
    fn nueva_linea_sin_historial(&mut self) {
        self.borrar_seleccion();
        let i = self.byte(self.linea, self.columna);
        let resto = self.lineas[self.linea].split_off(i);
        self.lineas.insert(self.linea + 1, resto);
        self.linea += 1;
        self.columna = 0;
    }

    // Retroceso: al principio de la línea la une con la
    // anterior.
    fn borrar_atras_sin_historial(&mut self) {
        if self.borrar_seleccion() {
            return;
        }

        if self.columna > 0 {
            self.columna -= 1;
            let i = self.byte(self.linea, self.columna);
            self.lineas[self.linea].remove(i);
        } else if self.linea > 0 {
            let actual = self.lineas.remove(self.linea);
            self.linea -= 1;
            self.columna = self.largo(self.linea);
            self.lineas[self.linea].push_str(&actual);
        }
    }

    // Supr: al final de la línea la une con la siguiente.
    fn suprimir_sin_historial(&mut self) {
        if self.borrar_seleccion() {
            return;
        }

        if self.columna < self.largo(self.linea) {
            let i = self.byte(self.linea, self.columna);
            self.lineas[self.linea].remove(i);
        } else if self.linea + 1 < self.lineas.len() {
            let siguiente = self.lineas.remove(self.linea + 1);
            self.lineas[self.linea].push_str(&siguiente);
        }
    }

    pub fn izquierda(&mut self) {
        if self.columna > 0 {
            self.columna -= 1;
        } else if self.linea > 0 {
            self.linea -= 1;
            self.columna = self.largo(self.linea);
        }
    }

    pub fn derecha(&mut self) {
        if self.columna < self.largo(self.linea) {
            self.columna += 1;
        } else if self.linea + 1 < self.lineas.len() {
            self.linea += 1;
            self.columna = 0;
        }
    }

    // Inicio / Fin: principio y final de la línea.
    pub fn inicio(&mut self) {
        self.columna = 0;
    }

    pub fn fin(&mut self) {
        self.columna = self.largo(self.linea);
    }

    // Ctrl + Inicio / Ctrl + Fin: principio y final de
    // todo el texto.
    pub fn inicio_texto(&mut self) {
        self.linea = 0;
        self.columna = 0;
    }

    pub fn fin_texto(&mut self) {
        self.linea = self.lineas.len() - 1;
        self.columna = self.largo(self.linea);
    }

    //
    // Mueve el cursor `filas_mover` filas de pantalla.
    //
    pub fn mover_filas(&mut self, filas_mover: isize) {
        let filas = self.filas(self.ancho);
        let (actual, x) = self.posicion_cursor(&filas);
        let actual = actual.min(filas.len() - 1);

        let destino = (actual as isize + filas_mover)
            .clamp(0, filas.len() as isize - 1) as usize;

        self.ir_a_fila(&filas, destino, x);
    }

    //
    // Ajusta `desplazamiento` para que el cursor se vea.
    //
    pub fn ajustar_desplazamiento(&mut self, fila_cursor: usize) {
        if fila_cursor < self.desplazamiento {
            self.desplazamiento = fila_cursor;
        } else if fila_cursor >= self.desplazamiento + self.alto {
            self.desplazamiento = fila_cursor + 1 - self.alto;
        }
    }
}

// ======================================================
// Ventana "Eliminar rama" (tecla Del): pregunta y dos
// botones, ACEPTAR y CANCELAR. Por seguridad empieza
// seleccionado CANCELAR. Eliminar mueve la rama, con
// todo su contenido, a la papelera; si ya estaba en la
// papelera, la borra de forma permanente.
// ======================================================

pub struct EliminarRama {
    pub id_arbol: i64,
    pub texto: String,
    //
    // Rama que queda seleccionada tras eliminar: la que
    // estaba justo encima en el árbol.
    //
    pub id_anterior: Option<i64>,
    pub aceptar: bool,
    //
    // true si la rama ya está en la papelera: se borra
    // de forma permanente, con todo su contenido.
    //
    pub permanente: bool,
}

impl EliminarRama {
    pub fn cambiar_boton(&mut self) {
        self.aceptar = !self.aceptar;
    }
}

// ======================================================
// Ventana "Eliminar nota" (Del en el panel Notas): igual
// que "Eliminar rama". Empieza en CANCELAR. Fuera de la
// papelera la nota pasa a 'Eliminadas'; dentro, se borra
// de forma permanente. También confirma el borrado de
// las notas marcadas con Shift + Del (`varias`, en el
// orden de la lista); con CANCELAR o Esc se vuelve al
// selector con las marcas.
// ======================================================

pub struct EliminarNota {
    pub id_nota: i64,
    pub titulo: String,
    pub varias: Vec<i64>,
    pub aceptar: bool,
    pub permanente: bool,
}

impl EliminarNota {
    pub fn cambiar_boton(&mut self) {
        self.aceptar = !self.aceptar;
    }
}

// ======================================================
// Ventana "Nueva base de datos" (Ctrl + n): pide el
// nombre del fichero y la descripción (BD_DESCRIPCION).
// Tab recorre Nombre -> Descripción -> ACEPTAR ->
// CANCELAR -> Nombre.
// ======================================================

#[derive(Clone, Copy, PartialEq)]
pub enum CampoBd {
    Nombre,
    Descripcion,
}

pub struct FormularioBd {
    pub nombre: CampoTexto,
    pub descripcion: CampoTexto,
    pub campo: CampoBd,
}

const FORMULARIO_BD_MAX_NOMBRE: usize = 50;
const FORMULARIO_BD_MAX_DESCRIPCION: usize = 100;

impl FormularioBd {

    //
    // Tab (o Shift + Tab) pasa de un campo al otro; Enter crea la
    // base y Esc cancela.
    //
    pub fn siguiente(&mut self) {
        self.campo = match self.campo {
            CampoBd::Nombre => CampoBd::Descripcion,
            CampoBd::Descripcion => CampoBd::Nombre,
        };
    }

    pub fn anterior(&mut self) {
        self.siguiente();
    }

    pub fn editar(&mut self, accion: impl FnOnce(&mut CampoTexto)) {
        match self.campo {
            CampoBd::Nombre => accion(&mut self.nombre),
            CampoBd::Descripcion => accion(&mut self.descripcion),
        }
    }

    pub fn izquierda(&mut self, extender: bool) {
        self.editar(|c| {
            c.preparar_movimiento(extender);
            c.izquierda();
        });
    }

    pub fn derecha(&mut self, extender: bool) {
        self.editar(|c| {
            c.preparar_movimiento(extender);
            c.derecha();
        });
    }

    //
    // Con `sobrescribir` (Ins, App.sobrescribir) el
    // carácter sustituye al que hay bajo el cursor.
    //
    pub fn escribir(&mut self, c: char, sobrescribir: bool) {
        match self.campo {

            //
            // En el nombre todo menos los caracteres que
            // prohíbe Windows (también en Linux, para que la
            // .db se pueda copiar de uno a otro); la extensión
            // .db se añade sola.
            //
            CampoBd::Nombre => {
                if !c.is_control() && !database::CARACTERES_PROHIBIDOS.contains(c) {
                    self.nombre.insertar(c, sobrescribir);
                }
            }

            CampoBd::Descripcion => {
                if !c.is_control() {
                    self.descripcion.insertar(c, sobrescribir);
                }
            }

        }
    }
}

// ======================================================
// Panel "Ajustes / Preferencias" (Ctrl + p, solo con un
// .db abierto): una línea por cada parámetro editable de
// TB_PREFERENCIAS, con su descripción y su campo. Tab y
// Shift + Tab cambian de campo; Enter guarda y vuelve;
// Esc sale sin guardar.
// ======================================================

pub struct CampoAjuste {
    pub nombre: String,
    pub descripcion: String,
    //
    // Valor leído de la base de datos, para saber si se
    // ha cambiado (parejas de porcentajes).
    //
    pub original: String,
    pub campo: CampoTexto,
    //
    // Porcentajes y tamaños de edición: solo se pueden
    // escribir (o pegar) dígitos.
    //
    pub solo_digitos: bool,
}

pub struct Ajustes {
    pub campos: Vec<CampoAjuste>,
    pub activo: usize,
    //
    // Primera fila visible si no caben todas (lo ajusta
    // el dibujo para que se vea el campo activo).
    //
    pub desplazamiento: usize,
    //
    // Si el dibujo debe mantener el campo activo a la
    // vista. La rueda del ratón lo pone a false y
    // cualquier tecla, a true.
    //
    pub seguir_activo: bool,
    //
    // Selector de colores (Enter en un campo de color):
    // posición del color elegido en COLORES_SELECTOR, o
    // None si está cerrado.
    //
    pub selector_color: Option<usize>,
    //
    // Panel del botón Exportar (None si está cerrado). El
    // botón Importar usa el selector de ficheros
    // (App.selector_bd).
    //
    pub exportar: Option<ExportarAjustes>,
}

//
// Detrás de los campos, el foco puede estar en los dos
// botones: Exportar (activo == campos.len()) e Importar
// (campos.len() + 1).
//
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BotonAjustes {
    Exportar,
    Importar,
}

const BOTONES_AJUSTES: [BotonAjustes; 2] = [BotonAjustes::Exportar, BotonAjustes::Importar];

// ======================================================
// Panel "Exportar ajustes" (botón Exportar): como el de
// "Nueva base de datos", con el nombre del fichero (la
// extensión .sanConfig.json se añade sola). Si el fichero
// ya existe, el primer Enter avisa y el segundo lo
// sobrescribe.
// ======================================================

pub struct ExportarAjustes {
    pub nombre: CampoTexto,
    //
    // Nombre del fichero que ya existía y del que ya se ha
    // avisado: si se vuelve a pulsar Enter con él, se
    // sobrescribe.
    //
    pub avisado: Option<String>,
}

impl ExportarAjustes {

    pub fn editar(&mut self, accion: impl FnOnce(&mut CampoTexto)) {
        accion(&mut self.nombre);
    }

    // Todo menos los caracteres que prohíbe Windows (como
    // en el nombre de una base de datos nueva).
    pub fn escribir(&mut self, c: char, sobrescribir: bool) {
        if !c.is_control() && !database::CARACTERES_PROHIBIDOS.contains(c) {
            self.editar(|campo| campo.insertar(c, sobrescribir));
        }
    }
}

// ======================================================
// Panel "Exportar rama" (Ctrl + e en Estructura): como
// "Exportar ajustes", solo con el nombre del fichero (la
// extensión .san.json se añade sola) y en la carpeta de
// san. Empieza con el nombre de la rama. Si el fichero ya
// existe, el primer Enter avisa y el segundo lo
// sobrescribe.
// ======================================================

pub struct ExportarRama {
    pub id_arbol: i64,
    pub rama: String,
    pub nombre: CampoTexto,
    pub avisado: Option<String>,
}

impl ExportarRama {

    pub fn editar(&mut self, accion: impl FnOnce(&mut CampoTexto)) {
        accion(&mut self.nombre);
    }

    pub fn escribir(&mut self, c: char, sobrescribir: bool) {
        if !c.is_control() && !database::CARACTERES_PROHIBIDOS.contains(c) {
            self.editar(|campo| campo.insertar(c, sobrescribir));
        }
    }
}

// ======================================================
// Colores del selector, en COLUMNAS_SELECTOR columnas:
// en cada fila el color y su versión clara.
// ======================================================

pub const COLORES_SELECTOR: [&str; 16] = [
    "Black", "DarkGray",
    "Red", "LightRed",
    "Green", "LightGreen",
    "Yellow", "LightYellow",
    "Blue", "LightBlue",
    "Magenta", "LightMagenta",
    "Cyan", "LightCyan",
    "Gray", "White",
];

pub const COLUMNAS_SELECTOR: usize = 2;

// Largo máximo de los campos: la descripción de la base
// de datos como en "Nueva base de datos"; los colores, el
// nombre más largo (LightMagenta, 12); los porcentajes,
// 2 dígitos (van del 30 al 70) y los tamaños de edición
// en caracteres, 3 (hasta 999). Cada campo se dibuja con
// el ancho de su largo máximo.
pub const AJUSTES_MAX_COLOR: usize = 12;
const AJUSTES_MAX_PORCENTAJE: usize = 2;
const AJUSTES_MAX_NUMERO: usize = 3;
const AJUSTES_MAX_VALOR: usize = 20;

// Largo máximo del nombre al exportar (como el de una base
// de datos nueva).
const EXPORTAR_MAX_NOMBRE: usize = FORMULARIO_BD_MAX_NOMBRE;

impl Ajustes {

    //
    // Tab / Shift + Tab: los campos y, detrás, los dos
    // botones, en bucle. Los botones cuentan como un solo
    // campo: se entra por Exportar y se sale de cualquiera
    // de los dos (de uno a otro, solo con ← →).
    //
    pub fn siguiente(&mut self) {
        let total = self.campos.len() + 1;
        let actual = self.activo.min(self.campos.len());
        self.activo = (actual + 1) % total;
    }

    pub fn anterior(&mut self) {
        let total = self.campos.len() + 1;
        let actual = self.activo.min(self.campos.len());
        self.activo = (actual + total - 1) % total;
    }

    //
    // ← → con el foco en un botón: al otro botón, en bucle
    // (sin salir a los campos; a ellos solo con Tab).
    //
    pub fn mover_boton(&mut self, adelante: bool) {
        let Some(boton) = self.activo.checked_sub(self.campos.len()) else {
            return;
        };

        let total = BOTONES_AJUSTES.len();
        let boton = (if adelante { boton + 1 } else { boton + total - 1 }) % total;

        self.activo = self.campos.len() + boton;
    }

    // Botón con el foco (None si está en un campo).
    pub fn boton_activo(&self) -> Option<BotonAjustes> {
        self.activo
            .checked_sub(self.campos.len())
            .and_then(|i| BOTONES_AJUSTES.get(i).copied())
    }

    //
    // Comprueba todos los valores del panel y devuelve los
    // que se guardarán (parámetro, valor), en el orden de
    // los campos. Parejas de porcentajes: si solo se ha
    // cambiado el segundo, manda él; si no, el primero. El
    // otro pasa a ser 100 - el que manda. Si alguno no
    // vale, devuelve su posición y el motivo.
    //
    pub fn valores(&self) -> Result<Vec<(String, String)>, (usize, String)> {
        let mut valores: Vec<(String, String)> = Vec::new();

        for (indice, campo) in self.campos.iter().enumerate() {
            let valor = database::comprobar_preferencia(&campo.nombre, &campo.campo.texto)
                .map_err(|motivo| (indice, motivo))?;

            valores.push((campo.nombre.clone(), valor));
        }

        let posicion = |nombre: &str| self.campos.iter().position(|campo| campo.nombre == nombre);

        for (primero, segundo) in database::PAREJAS_PORCENTAJE {
            let (Some(i), Some(j)) = (posicion(primero), posicion(segundo)) else {
                continue;
            };

            let cambiado = |k: usize| {
                self.campos[k].campo.texto.trim() != self.campos[k].original.trim()
            };

            let (manda, sigue) = if cambiado(j) && !cambiado(i) { (j, i) } else { (i, j) };

            let valor: u16 = valores[manda].1.parse().unwrap_or(0);
            valores[sigue].1 = (100 - valor).to_string();
        }

        Ok(valores)
    }

    //
    // Pone en el panel los valores importados que valen
    // (los de parámetros que no están en el panel se
    // ignoran) y, en cada pareja de porcentajes, el
    // segundo como 100 - el primero. Devuelve cuántos no
    // valían.
    //
    pub fn poner_importados(&mut self, valores: &[(String, String)]) -> usize {
        let mut no_validos = 0;

        for (nombre, valor) in valores {
            if nombre == database::PARAM_BD_DESCRIPCION {
                continue;
            }

            let Some(indice) = self.campos.iter().position(|campo| campo.nombre == *nombre) else {
                continue;
            };

            match database::comprobar_preferencia(nombre, valor) {
                Ok(valor) => self.poner_valor(indice, &valor),
                Err(_) => no_validos += 1,
            }
        }

        for (primero, segundo) in database::PAREJAS_PORCENTAJE {
            let posicion = |nombre: &str| self.campos.iter().position(|campo| campo.nombre == nombre);

            let (Some(i), Some(j)) = (posicion(primero), posicion(segundo)) else {
                continue;
            };

            if let Ok(numero) = self.campos[i].campo.texto.trim().parse::<u16>() {
                self.poner_valor(j, &(100u16.saturating_sub(numero)).to_string());
            }
        }

        no_validos
    }

    pub fn editar(&mut self, accion: impl FnOnce(&mut CampoTexto)) {
        if let Some(campo) = self.campos.get_mut(self.activo) {
            accion(&mut campo.campo);
        }
    }

    //
    // En los porcentajes, tamaños y colores se escribe
    // siempre en modo sobrescribir (Ins no lo cambia).
    //
    pub fn escribir(&mut self, c: char, sobrescribir: bool) {
        let solo_digitos = self.campo_solo_digitos();
        let sobrescribir = sobrescribir || self.campo_sobrescribe();

        if !c.is_control() && (!solo_digitos || c.is_ascii_digit()) {
            self.editar(|campo| campo.insertar(c, sobrescribir));
        }
    }

    //
    // Al salir de un campo de números o de color (Tab,
    // Shift + Tab o Enter): los porcentajes de las
    // parejas, el tamaño del panel de edición de la nota y
    // los colores (#RRGGBB o del menú). Si su valor no
    // vale, devuelve el motivo (y no se sale del campo);
    // si vale, lo deja escrito como se guardará y, en las
    // parejas, pone en su compañero 100 - el valor.
    //
    pub fn comprobar_al_salir(&mut self) -> Result<(), String> {
        let Some(campo) = self.campos.get(self.activo) else {
            return Ok(());
        };

        if !campo.solo_digitos && !database::es_color(&campo.nombre) {
            return Ok(());
        }

        let nombre = campo.nombre.as_str();
        let valor = database::comprobar_preferencia(nombre, &campo.campo.texto)?;

        let companero = database::PAREJAS_PORCENTAJE.iter().find_map(|(a, b)| {
            if *a == nombre {
                Some(*b)
            } else if *b == nombre {
                Some(*a)
            } else {
                None
            }
        });

        self.poner_valor(self.activo, &valor);

        let Some(companero) = companero else {
            return Ok(());
        };

        let numero: u16 = valor.parse().unwrap_or(0);

        if let Some(j) = self.campos.iter().position(|campo| campo.nombre == companero) {
            self.poner_valor(j, &(100 - numero).to_string());
        }

        Ok(())
    }

    //
    // Cambia el texto del campo `indice` (si es otro), con
    // el cursor donde empieza al abrir el panel.
    //
    fn poner_valor(&mut self, indice: usize, valor: &str) {
        let Some(campo) = self.campos.get_mut(indice) else {
            return;
        };

        if campo.campo.texto == valor {
            return;
        }

        let mut nuevo = CampoTexto::new(valor, campo.campo.maximo());

        if campo.solo_digitos {
            nuevo.inicio();
        }

        campo.campo = nuevo;
    }

    // Si el campo activo es un color.
    pub fn campo_es_color(&self) -> bool {
        self.campos
            .get(self.activo)
            .is_some_and(|campo| database::es_color(&campo.nombre))
    }

    //
    // Enter en un color: abre el selector con el color del
    // campo marcado (o el primero, si no está en la lista,
    // como un #RRGGBB).
    //
    pub fn abrir_selector_color(&mut self) {
        if !self.campo_es_color() {
            return;
        }

        let normalizar = |texto: &str| {
            texto
                .chars()
                .filter(|c| !matches!(c, ' ' | '-' | '_'))
                .collect::<String>()
                .to_lowercase()
        };

        let actual = normalizar(&self.campos[self.activo].campo.texto);

        let posicion = COLORES_SELECTOR
            .iter()
            .position(|color| normalizar(color) == actual)
            .unwrap_or(0);

        self.selector_color = Some(posicion);
    }

    pub fn cerrar_selector_color(&mut self) {
        self.selector_color = None;
    }

    //
    // Flechas en el selector:
    //   - ↑ ↓ recorren los colores columna a columna, en
    //     bucle: del último de una columna se pasa al
    //     primero de la siguiente, y del último de la
    //     última al primero de la primera (y al revés con
    //     ↑);
    //   - → pasa a la columna de la derecha y ← a la de la
    //     izquierda, en la misma fila (en la última o la
    //     primera columna no hacen nada).
    //
    pub fn mover_selector_color(&mut self, columnas: isize, filas: isize) {
        let Some(posicion) = self.selector_color else {
            return;
        };

        let total = COLORES_SELECTOR.len();
        let total_filas = total / COLUMNAS_SELECTOR;
        let fila = posicion / COLUMNAS_SELECTOR;
        let columna = posicion % COLUMNAS_SELECTOR;

        let (fila, columna) = if filas != 0 {
            //
            // Orden por columnas: arriba a abajo, columna a
            // columna.
            //
            let orden = columna * total_filas + fila;
            let orden = (orden as isize + filas).rem_euclid(total as isize) as usize;

            (orden % total_filas, orden / total_filas)
        } else {
            let columna = (columna as isize + columnas)
                .clamp(0, COLUMNAS_SELECTOR as isize - 1) as usize;

            (fila, columna)
        };

        self.selector_color = Some(fila * COLUMNAS_SELECTOR + columna);
    }

    //
    // Enter en el selector: el color elegido pasa al campo
    // (se puede deshacer con Ctrl + z) y se cierra.
    //
    pub fn elegir_color(&mut self) {
        let Some(posicion) = self.selector_color.take() else {
            return;
        };

        let color = COLORES_SELECTOR[posicion];

        self.editar(|campo| {
            campo.seleccionar_todo();
            campo.pegar(color, Some);
        });
    }

    // Si el campo activo va siempre en modo sobrescribir
    // (porcentajes, tamaños y colores).
    pub fn campo_sobrescribe(&self) -> bool {
        self.campos
            .get(self.activo)
            .is_some_and(|campo| campo.solo_digitos || database::es_color(&campo.nombre))
    }

    // Si en el campo activo solo se pueden escribir dígitos.
    pub fn campo_solo_digitos(&self) -> bool {
        self.campos
            .get(self.activo)
            .is_some_and(|campo| campo.solo_digitos)
    }
}

// ======================================================
// Selector de ficheros de la carpeta de san. Se usa para:
//   - abrir una base de datos: al arrancar, cuando hay más
//     de un .db, y con Ctrl + o. Enter abre la
//     seleccionada; Esc deja la pantalla vacía (o la base
//     que había);
//   - importar ajustes (botón Importar de Ajustes): los
//     .sanConfig.json. Enter importa el seleccionado y Esc
//     vuelve a Ajustes. Si no hay ninguno, solo se puede
//     volver.
// ======================================================

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UsoSelector {
    AbrirBd,
    ImportarAjustes,
    //
    // Ctrl + l en Estructura: los .san.json, para
    // importarlos dentro de la rama con ese ID_ARBOL.
    //
    ImportarRama(i64),
}

pub struct BdDisponible {
    pub ruta: PathBuf,
    //
    // Lo que se ve en la columna "Fichero" (el nombre con
    // su extensión).
    //
    pub fichero: String,
    //
    // Texto del recuadro de abajo: la descripción de la
    // base de datos, o la ruta del fichero de ajustes
    // entre comillas.
    //
    pub descripcion: Option<String>,
    //
    // ULTIMA_ACTUALIZACION_DB, o la fecha del fichero de
    // ajustes (None si no se puede leer).
    //
    pub actualizada: Option<String>,
}

pub struct SelectorBd {
    pub uso: UsoSelector,
    pub bases: Vec<BdDisponible>,
    pub estado: ListState,
    //
    // Filas de la lista a la vista en el último dibujo
    // (para RePág / AvPág).
    //
    pub filas: usize,
}

impl SelectorBd {

    pub fn mover(&mut self, desplazamiento: isize) {
        if self.bases.is_empty() {
            return;
        }

        let ultimo = self.bases.len() as isize - 1;
        let actual = self.estado.selected().unwrap_or(0) as isize;

        self.estado.select(Some((actual + desplazamiento).clamp(0, ultimo) as usize));
    }

    pub fn inicio(&mut self) {
        self.mover(isize::MIN / 2);
    }

    pub fn fin(&mut self) {
        self.mover(isize::MAX / 2);
    }

    // RePág / AvPág: tantas filas como se ven.
    pub fn pagina_arriba(&mut self) {
        self.mover(-(self.filas.max(1) as isize));
    }

    pub fn pagina_abajo(&mut self) {
        self.mover(self.filas.max(1) as isize);
    }
}

// ======================================================
// Trasladar rama (Ctrl + t): panel "Destino" con el árbol
// para elegir dónde colgar la rama. Los destinos
// imposibles no se dibujan: ni la propia rama con sus
// descendientes, ni 'Eliminadas' con su contenido. El
// padre actual sí, porque de él cuelgan otras ramas,
// pero en gris y la selección lo salta.
//
// Duplicar rama (Ctrl + d) usa el mismo panel y los
// mismos destinos.
// ======================================================

pub struct TrasladarRama {
    pub id_arbol: i64,
    pub texto: String,
    //
    // true con Ctrl + d (duplicar la rama), false con
    // Ctrl + t (trasladarla o mover una nota).
    //
    pub duplicar: bool,
    //
    // Posiciones en `nodos_arbol` de las ramas que se ven
    // en el panel, y si cada una puede ser destino.
    //
    pub lineas: Vec<usize>,
    pub validas: Vec<bool>,
    pub estado: ListState,
    //
    // Filas visibles en el último dibujo (RePág / AvPág).
    //
    pub filas: usize,
}

impl TrasladarRama {

    //
    // Selecciona la línea válida más cercana a `objetivo`
    // buscando primero en la dirección del movimiento
    // (`hacia_abajo`) y, si no hay, en la contraria.
    //
    fn seleccionar(&mut self, objetivo: isize, hacia_abajo: bool) {
        let total = self.lineas.len() as isize;

        if total == 0 {
            return;
        }

        let objetivo = objetivo.clamp(0, total - 1);

        let buscar = |desde: isize, paso: isize| {
            let mut i = desde;
            while i >= 0 && i < total {
                if self.validas[i as usize] {
                    return Some(i as usize);
                }
                i += paso;
            }
            None
        };

        let (primero, segundo) = if hacia_abajo { (1, -1) } else { (-1, 1) };

        let elegida = buscar(objetivo, primero).or_else(|| buscar(objetivo, segundo));

        if let Some(elegida) = elegida {
            self.estado.select(Some(elegida));
        }
    }

    fn actual(&self) -> isize {
        self.estado.selected().unwrap_or(0) as isize
    }

    pub fn arriba(&mut self) {
        let objetivo = self.actual() - 1;
        let antes = self.estado.selected();
        self.seleccionar(objetivo, false);

        //
        // Si por encima no hay ninguna válida, no se baja.
        //
        if self.estado.selected().map(|s| s as isize) > Some(objetivo) {
            self.estado.select(antes);
        }
    }

    pub fn abajo(&mut self) {
        let objetivo = self.actual() + 1;
        let antes = self.estado.selected();
        self.seleccionar(objetivo, true);

        if self.estado.selected().map(|s| s as isize) < Some(objetivo) {
            self.estado.select(antes);
        }
    }

    pub fn inicio(&mut self) {
        self.seleccionar(0, true);
    }

    pub fn fin(&mut self) {
        self.seleccionar(isize::MAX / 2, false);
    }

    pub fn pagina_arriba(&mut self) {
        let objetivo = self.actual() - self.filas.max(1) as isize;
        self.seleccionar(objetivo, false);
    }

    pub fn pagina_abajo(&mut self) {
        let objetivo = self.actual() + self.filas.max(1) as isize;
        self.seleccionar(objetivo, true);
    }

    // Posición en `nodos_arbol` del destino elegido.
    fn destino(&self) -> Option<usize> {
        let posicion = self.estado.selected()?;

        if !*self.validas.get(posicion)? {
            return None;
        }

        self.lineas.get(posicion).copied()
    }
}

// ======================================================
// Mover nota (Ctrl + t en el panel Notas): el panel
// Estructura pasa a mostrar el árbol completo (todas las
// ramas expandidas, sin 'Eliminadas' ni su contenido)
// para elegir la rama de destino. La rama de la nota va
// en gris y la selección la salta; empieza en 'root'.
// El estado real del árbol (ramas contraídas, rama
// seleccionada) no se toca, así que al terminar todo
// queda como estaba. `destinos` usa la misma selección
// que el panel "Destino" (TrasladarRama); su `id_arbol`
// y `texto` son los de la rama de la nota.
// ======================================================

// ======================================================
// Marcar varias notas (Shift + Del en el panel Notas,
// también en 'root' y en 'Eliminadas'): desaparece la ▶,
// la barra espaciadora marca (✅) o desmarca la nota
// seleccionada y baja a la siguiente, y las teclas de
// cursor se mueven como siempre. Solo se sale con Esc
// (cancela) o Enter (confirma); el resto de teclas se
// ignoran. Shift + t (trasladar) y Shift + d (duplicar)
// usan el mismo selector.
//
// Shift + Inicio / Fin / ↑ / ↓ en el panel Notas (o ya en
// el selector) invierten la marca de un tramo de notas. Si se entra así,
// el selector no tiene acción (`accion` None): Enter no
// hace nada y la acción se elige al final con Shift + t,
// Shift + d o Shift + Del. Sin ayuda en pantalla (a
// propósito, de momento).
// ======================================================

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AccionMarcar {
    Borrar,
    Trasladar,
    Duplicar,
}

pub struct MarcarNotas {
    pub accion: Option<AccionMarcar>,
    pub marcadas: HashSet<i64>,
}

pub struct MoverNota {
    pub id_nota: i64,
    pub titulo: String,
    //
    // Notas marcadas con Shift + t (en el orden de la
    // lista); vacío con Ctrl + t. Con Esc se vuelve al
    // selector con las marcas.
    //
    pub varias: Vec<i64>,
    //
    // true con Shift + d: se duplican las notas en lugar
    // de moverlas, y la rama de origen también puede ser
    // destino.
    //
    pub duplicar: bool,
    pub destinos: TrasladarRama,
}

// ======================================================
// Nueva nota (tecla Ins en el panel Notas): panel
// "Nueva nota" de ANCHO_EDICION_NOTAS x
// ALTO_EDICION_NOTAS (TB_PREFERENCIAS) con el título y,
// debajo, el texto de la nota. Tab pasa de uno a otro,
// Ctrl + g la guarda y Esc la cancela (si se ha escrito
// algo, antes pregunta "¿Descartar los cambios?" con los
// botones SÍ y NO; empieza en NO).
// ======================================================

const NUEVA_NOTA_MAX_TITULO: usize = 100;

// ======================================================
// Editar título (Ctrl + r en el panel Notas): panel
// "Editar título" de 5 filas y ANCHO_EDICION_NOTAS
// columnas con el título de la nota seleccionada entre
// corchetes y, debajo, los botones ACEPTAR y CANCELAR.
// Tab pasa del campo a los botones; Enter en el campo o
// en ACEPTAR guarda y en CANCELAR cierra; Esc cancela.
// ======================================================

pub struct EditarTitulo {
    pub id_nota: i64,
    pub titulo_original: String,
    pub titulo: CampoTexto,
}

impl EditarTitulo {

    //
    // Un solo campo y sin botones: Enter guarda y Esc
    // cancela.
    //
    pub fn editar(&mut self, accion: impl FnOnce(&mut CampoTexto)) {
        accion(&mut self.titulo);
    }

    pub fn izquierda(&mut self, extender: bool) {
        self.titulo.preparar_movimiento(extender);
        self.titulo.izquierda();
    }

    pub fn derecha(&mut self, extender: bool) {
        self.titulo.preparar_movimiento(extender);
        self.titulo.derecha();
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum CampoNota {
    Titulo,
    Texto,
}

pub struct NuevaNota {
    pub id_arbol: i64,
    //
    // None: nota nueva. Some: se edita esa nota (Enter en
    // "Vista de la Nota"); el panel se titula "Editar
    // nota".
    //
    pub id_nota: Option<i64>,
    //
    // Título y texto al abrir el panel, para saber si ha
    // cambiado algo.
    //
    pub titulo_original: String,
    pub texto_original: String,
    pub titulo: CampoTexto,
    pub texto: AreaTexto,
    pub campo: CampoNota,
    //
    // Panel "¿Descartar los cambios?" abierto: Some(true)
    // con SÍ seleccionado, Some(false) con NO.
    //
    pub descartar: Option<bool>,
}

impl NuevaNota {

    // true si el título o el texto han cambiado.
    pub fn hay_cambios(&self) -> bool {
        self.titulo.texto != self.titulo_original
            || self.texto.texto() != self.texto_original
    }

    // Tab, ← o → en "¿Descartar los cambios?".
    pub fn cambiar_boton_descartar(&mut self) {
        if let Some(si) = self.descartar.as_mut() {
            *si = !*si;
        }
    }

    pub fn cambiar_campo(&mut self) {
        self.campo = match self.campo {
            CampoNota::Titulo => CampoNota::Texto,
            CampoNota::Texto => CampoNota::Titulo,
        };
    }

    //
    // Teclas de edición: van al campo con el foco.
    //
    pub fn tecla_caracter(&mut self, c: char, sobrescribir: bool) {
        match self.campo {
            CampoNota::Titulo => self.titulo.insertar(c, sobrescribir),
            CampoNota::Texto => self.texto.escribir(c, sobrescribir),
        }
    }

    pub fn enter(&mut self) {
        match self.campo {
            CampoNota::Titulo => self.campo = CampoNota::Texto,
            CampoNota::Texto => self.texto.nueva_linea(),
        }
    }

    pub fn borrar_atras(&mut self) {
        match self.campo {
            CampoNota::Titulo => self.titulo.borrar_atras(),
            CampoNota::Texto => self.texto.borrar_atras(),
        }
    }

    pub fn suprimir(&mut self) {
        match self.campo {
            CampoNota::Titulo => self.titulo.suprimir(),
            CampoNota::Texto => self.texto.suprimir(),
        }
    }

    //
    // Teclas de movimiento. `extender` (Shift) selecciona
    // en el título y en el texto de la nota.
    //
    pub fn izquierda(&mut self, extender: bool) {
        match self.campo {
            CampoNota::Titulo => {
                self.titulo.preparar_movimiento(extender);
                self.titulo.izquierda();
            }
            CampoNota::Texto => {
                self.texto.preparar_movimiento(extender);
                self.texto.izquierda();
            }
        }
    }

    pub fn derecha(&mut self, extender: bool) {
        match self.campo {
            CampoNota::Titulo => {
                self.titulo.preparar_movimiento(extender);
                self.titulo.derecha();
            }
            CampoNota::Texto => {
                self.texto.preparar_movimiento(extender);
                self.texto.derecha();
            }
        }
    }

    //
    // Inicio y Fin: principio y final de la línea; con
    // `todo` (Ctrl), de todo el texto de la nota.
    //
    pub fn inicio(&mut self, extender: bool, todo: bool) {
        match self.campo {
            CampoNota::Titulo => {
                self.titulo.preparar_movimiento(extender);
                self.titulo.inicio();
            }
            CampoNota::Texto => {
                self.texto.preparar_movimiento(extender);

                if todo {
                    self.texto.inicio_texto();
                } else {
                    self.texto.inicio();
                }
            }
        }
    }

    pub fn fin(&mut self, extender: bool, todo: bool) {
        match self.campo {
            CampoNota::Titulo => {
                self.titulo.preparar_movimiento(extender);
                self.titulo.fin();
            }
            CampoNota::Texto => {
                self.texto.preparar_movimiento(extender);

                if todo {
                    self.texto.fin_texto();
                } else {
                    self.texto.fin();
                }
            }
        }
    }

    //
    // Arriba, abajo y las páginas solo se mueven dentro
    // del texto; para cambiar de campo, Tab (o Enter en el
    // título).
    //
    fn mover_texto(&mut self, filas: isize, extender: bool) {
        if self.campo == CampoNota::Texto {
            self.texto.preparar_movimiento(extender);
            self.texto.mover_filas(filas);
        }
    }

    pub fn arriba(&mut self, extender: bool) {
        self.mover_texto(-1, extender);
    }

    pub fn abajo(&mut self, extender: bool) {
        self.mover_texto(1, extender);
    }

    pub fn pagina_arriba(&mut self, extender: bool) {
        let alto = self.texto.alto.max(1) as isize;
        self.mover_texto(-alto, extender);
    }

    pub fn pagina_abajo(&mut self, extender: bool) {
        let alto = self.texto.alto.max(1) as isize;
        self.mover_texto(alto, extender);
    }
}

// ======================================================
// Aviso "no es una base de datos de SAN": se muestra al
// intentar abrir un .db que no cumple. Enter o Esc lo
// cierran (si venía del selector, se vuelve a él).
// ======================================================

pub struct AvisoBd {
    pub nombre: String,
    pub motivo: String,
}

//
// Partes de la línea superior:
//
//   [notas.db] - [Descripción] - Últ. actualización dd.mm.yyyy hh:mm
//
// Por separado para que, si no cabe, se recorte solo la
// descripción.
//
pub struct TituloBd {
    pub fichero: String,
    pub descripcion: String,
    pub actualizacion: String,
}

//
// Aviso de datos huérfanos: al cargar el árbol se han
// movido notas o ramas huérfanas a 'Eliminadas'.
//
pub struct AvisoHuerfanas {
    pub nombre: String,
    pub notas: usize,
    pub ramas: usize,
}

//
// Zonas de la pantalla donde se dibujó cada panel la última
// vez (las pone el dibujo), para saber en cuál se ha hecho
// clic. Vacías (Rect::default) si no se ven.
//
#[derive(Default, Clone, Copy)]
pub struct ZonasPaneles {
    pub estructura: Rect,
    pub notas: Rect,
    pub vista_nota: Rect,
    pub resultados_lista: Rect,
    pub resultados_nota: Rect,
}

pub struct App {
    //
    // Zonas de los paneles para el ratón.
    //
    pub zonas: ZonasPaneles,
    pub panel_activo: PanelActivo,
    pub nodos_arbol: Vec<NodoArbol>,
    //
    // Ramas contraídas (ID_ARBOL) y posiciones en
    // `nodos_arbol` de las ramas visibles, en orden. La
    // selección de `estado_arbol` es una posición dentro
    // de `visibles`.
    //
    pub contraidas: HashSet<i64>,
    pub visibles: Vec<usize>,
    pub estado_arbol: ListState,
    pub mensaje: Option<String>,
    //
    // Si es true el mensaje se muestra solo, sin los
    // atajos de la línea inferior.
    //
    pub mensaje_solo: bool,
    //
    // Modo de escritura en los campos de texto (títulos,
    // nombres, descripciones y texto de la nota): false
    // inserta, true sobrescribe. Ins lo cambia mientras
    // se escribe; empieza siempre insertando (el estado
    // de la tecla Ins no llega al programa). El cursor es
    // un bloque al insertar y una barra al sobrescribir.
    //
    pub sobrescribir: bool,
    pub ayuda_visible: bool,
    pub formulario_rama: Option<FormularioRama>,
    pub eliminar_rama: Option<EliminarRama>,
    pub formulario_bd: Option<FormularioBd>,
    pub exportar_rama: Option<ExportarRama>,
    pub ajustes: Option<Ajustes>,
    pub selector_bd: Option<SelectorBd>,
    pub aviso_bd: Option<AvisoBd>,
    pub aviso_huerfanas: Option<AvisoHuerfanas>,
    pub trasladar_rama: Option<TrasladarRama>,
    pub mover_nota: Option<MoverNota>,
    pub marcar_notas: Option<MarcarNotas>,
    pub buscar: Option<Buscar>,
    pub resultados: Option<Resultados>,
    //
    // Último texto buscado: la ventana "Buscar" se abre
    // con él, seleccionado.
    //
    pub ultima_busqueda: String,
    pub nueva_nota: Option<NuevaNota>,
    pub editar_titulo: Option<EditarTitulo>,
    pub eliminar_nota: Option<EliminarNota>,
    //
    // Portapapeles del sistema (Ctrl + c / x / v en el
    // texto de la nota). Se abre la primera vez que se
    // usa y se mantiene abierto: en Linux lo copiado solo
    // está disponible mientras siga abierto.
    //
    portapapeles: Option<arboard::Clipboard>,
    //
    // Línea superior de la base de datos abierta (None
    // sin ninguna).
    //
    pub titulo_bd: Option<TituloBd>,
    //
    // Porcentajes de los paneles de la base de datos
    // abierta (TB_PREFERENCIAS); sin ninguna, los de
    // config.rs.
    //
    pub proporciones: database::Proporciones,
    //
    // Colores de los paneles de la base de datos abierta
    // (TB_PREFERENCIAS); sin ninguna, los del terminal.
    //
    pub colores: database::Colores,
    //
    // Tamaño (columnas y filas) de los paneles en modo
    // editar Nota de la base de datos abierta
    // (TB_PREFERENCIAS); sin ninguna, los de config.rs.
    //
    pub edicion_notas: database::EdicionNotas,

    //
    // Filas visibles del panel Estructura en el último
    // dibujo (para RePág / AvPág).
    //
    pub filas_estructura: usize,

    //
    // Panel Notas: notas de la rama `rama_notas` (la
    // última en la que se pulsó Enter), su selección y
    // las filas visibles en el último dibujo.
    //
    pub rama_notas: Option<i64>,
    pub notas: Vec<Nota>,
    pub estado_notas: ListState,
    pub filas_notas: usize,

    //
    // Nota cargada en "Vista de la Nota" (Enter en Notas):
    // su ID y su texto.
    //
    pub nota_vista: Option<NotaVista>,
}

// ======================================================
// Búsqueda (F8): la ventana "Buscar" pide el texto y, si
// hay notas cuyo título lo contiene (en toda la base,
// también en 'Eliminadas'), la pantalla pasa a mostrar
// los resultados: a la izquierda la lista de notas
// encontradas y a la derecha la nota seleccionada (solo
// lectura); arriba, en tres filas centradas, la rama
// completa, el título y las fechas. Tab pasa de la lista
// a la nota y vuelve; Enter va a la nota en la pantalla
// normal y Esc vuelve sin tocar nada.
// ======================================================

pub struct Buscar {
    pub texto: CampoTexto,
}

const BUSCAR_MAX_TEXTO: usize = 100;

pub struct Resultados {
    pub notas: Vec<tree::NotaEncontrada>,
    pub estado: ListState,
    //
    // Filas visibles de la lista en el último dibujo
    // (RePág / AvPág).
    //
    pub filas: usize,
    //
    // Texto de la nota seleccionada, con su scroll.
    //
    pub vista: Option<NotaVista>,
    //
    // true con el foco en la nota; false en la lista.
    //
    pub en_nota: bool,
}

impl Resultados {

    pub fn seleccionada(&self) -> Option<&tree::NotaEncontrada> {
        self.notas.get(self.estado.selected()?)
    }
}

pub struct NotaVista {
    pub id_nota: i64,
    pub texto: String,
    //
    // Scroll de "Vista de la Nota": primera fila visible,
    // filas que caben y filas totales del texto partido
    // (las dos últimas las actualiza el dibujo).
    //
    pub desplazamiento: usize,
    pub filas: usize,
    pub total: usize,
    //
    // Texto con cursor y selección, en solo lectura (el
    // mismo AreaTexto del editor): en el panel "Vista de
    // la Nota" se mueve el cursor, se selecciona con Shift
    // y se copia con Ctrl + c. Lleva su propio scroll; el
    // de arriba lo usa la vista de los resultados de F8.
    //
    pub area: AreaTexto,
}

impl NotaVista {

    pub fn new(id_nota: i64, texto: String) -> Self {
        Self {
            id_nota,
            area: AreaTexto::desde(&texto),
            texto,
            desplazamiento: 0,
            filas: 1,
            total: 0,
        }
    }

    // Última fila en la que puede empezar la vista.
    pub fn desplazamiento_maximo(&self) -> usize {
        self.total.saturating_sub(self.filas)
    }
}

impl App {
    //
    // Arranca sin base de datos y mira cuántos .db hay en
    // la carpeta de SAN: con uno se abre directamente y
    // con varios se muestra el selector. Sin ninguno la
    // pantalla queda vacía (Ctrl + n crea una).
    //
    pub fn new() -> Self {
        let mut app = Self {
            zonas: ZonasPaneles::default(),
            panel_activo: PanelActivo::Estructura,
            nodos_arbol: Vec::new(),
            contraidas: HashSet::new(),
            visibles: Vec::new(),
            estado_arbol: ListState::default(),
            mensaje: None,
            mensaje_solo: false,
            sobrescribir: false,
            ayuda_visible: false,
            formulario_rama: None,
            eliminar_rama: None,
            formulario_bd: None,
            exportar_rama: None,
            ajustes: None,
            selector_bd: None,
            aviso_bd: None,
            aviso_huerfanas: None,
            trasladar_rama: None,
            mover_nota: None,
            marcar_notas: None,
            buscar: None,
            resultados: None,
            ultima_busqueda: String::new(),
            nueva_nota: None,
            editar_titulo: None,
            eliminar_nota: None,
            portapapeles: None,
            titulo_bd: None,
            proporciones: database::Proporciones::default(),
            colores: database::Colores::default(),
            edicion_notas: database::EdicionNotas::default(),
            filas_estructura: 1,
            rama_notas: None,
            notas: Vec::new(),
            estado_notas: ListState::default(),
            filas_notas: 1,
            nota_vista: None,
        };

        //
        // Con "--ficherodb" se abre ese fichero directamente.
        //
        if let Some(fichero) = config::obtener_fichero_inicial() {
            app.abrir_bd(&fichero);
            return app;
        }

        let bases = database::listar_bd();

        match bases.as_slice() {

            [] => {}

            [unica] => app.abrir_bd(unica),

            _ => app.mostrar_selector_bd(bases),
        }

        app
    }

    //
    // Selector con las bases de datos `bases`. Empieza
    // seleccionada la activa (si está en la lista) o la
    // primera.
    //
    fn mostrar_selector_bd(&mut self, rutas: Vec<PathBuf>) {
        let activa = database::bd_activa();

        let posicion = rutas
            .iter()
            .position(|ruta| Some(ruta) == activa.as_ref())
            .unwrap_or(0);

        let bases: Vec<BdDisponible> = rutas
            .into_iter()
            .map(|ruta| BdDisponible {
                fichero: database::nombre_fichero(&ruta),
                descripcion: database::leer_descripcion(&ruta),
                actualizada: database::leer_ultima_actualizacion(&ruta),
                ruta,
            })
            .collect();

        let mut estado = ListState::default();
        estado.select(Some(posicion));

        self.selector_bd = Some(SelectorBd {
            uso: UsoSelector::AbrirBd,
            bases,
            estado,
            filas: 1,
        });
    }

    // ======================================================
    // Otra base de datos (Ctrl + o): abre el selector para
    // cambiar de base de datos. Esc deja la actual.
    // ======================================================

    pub fn abrir_otra_bd(&mut self) {
        let bases = database::listar_bd();

        if bases.is_empty() {
            self.mensaje = Some(format!(
                "{} No hay ninguna base de datos. Usa ({}) para crear una nueva.",
                config::ICONO_ELIMINAR_RAMA,
                teclas::NUEVA_BD.texto()
            ));
            self.mensaje_solo = true;
            return;
        }

        self.mostrar_selector_bd(bases);
    }

    // ======================================================
    // Abrir base de datos
    // ======================================================

    //
    // Si la base de datos no es de SAN se muestra el aviso
    // y no cambia nada; si es válida pasa a ser la activa
    // y se carga su árbol.
    //
    fn abrir_bd(&mut self, ruta: &Path) {
        if let Err(motivo) = database::activar_bd(ruta) {
            self.aviso_bd = Some(AvisoBd {
                nombre: database::nombre_fichero(ruta),
                motivo,
            });
            return;
        }

        self.selector_bd = None;
        self.panel_activo = PanelActivo::Estructura;
        let error_contraidas = match tree::leer_contraidas() {
            Ok(contraidas) => {
                self.contraidas = contraidas;
                None
            }
            Err(e) => {
                self.contraidas.clear();
                Some(e)
            }
        };
        self.rama_notas = None;
        self.notas.clear();
        self.estado_notas = ListState::default();
        self.nota_vista = None;
        self.nodos_arbol.clear();
        self.estado_arbol = ListState::default();
        self.recargar_arbol(tree::ID_ARBOL_ROOT);

        //
        // Las notas de 'root' se ven desde el principio en
        // el panel Notas (como si se pulsara Enter en ella).
        //
        self.mostrar_notas_rama();

        if let Some(e) = error_contraidas {
            if self.mensaje.is_none() {
                self.mensaje = Some(format!(
                    "{} Error al leer las ramas contraídas: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }

        self.cargar_preferencias(ruta);
    }

    //
    // Lee de `ruta` los porcentajes, colores y tamaños de
    // edición. Si alguno no vale se usa uno corregido y se
    // avisa en la línea inferior.
    //
    fn cargar_preferencias(&mut self, ruta: &Path) {
        let (proporciones, mut problemas) = database::leer_proporciones(ruta);
        let (colores, problemas_colores) = database::leer_colores(ruta);
        let (edicion_notas, problemas_edicion) = database::leer_edicion_notas(ruta);

        self.proporciones = proporciones;
        self.colores = colores;
        self.edicion_notas = edicion_notas;

        problemas.extend(problemas_colores);
        problemas.extend(problemas_edicion);

        if !problemas.is_empty() && self.mensaje.is_none() {
            self.mensaje = Some(format!(
                "{} Valores no válidos en TB_PREFERENCIAS ({}): se usan valores corregidos.",
                config::ICONO_WARNING,
                problemas.join(", ")
            ));
            self.mensaje_solo = true;
        }
    }

    // Enter en el selector.
    pub fn abrir_bd_seleccionada(&mut self) {
        let ruta = self.selector_bd.as_ref().and_then(|selector| {
            let posicion = selector.estado.selected()?;
            selector.bases.get(posicion).map(|bd| bd.ruta.clone())
        });

        let Some(ruta) = ruta else {
            return;
        };

        //
        // Si es la base de datos que ya está abierta, solo
        // se cierra el selector: todo sigue como estaba.
        //
        if database::bd_activa().as_deref() == Some(ruta.as_path()) {
            self.selector_bd = None;
            return;
        }

        self.abrir_bd(&ruta);
    }

    // Esc en el selector: se cierra sin cambiar nada (al
    // arrancar, la pantalla queda vacía).
    pub fn cerrar_selector_bd(&mut self) {
        self.selector_bd = None;
    }

    pub fn cerrar_aviso_bd(&mut self) {
        self.aviso_bd = None;
    }

    pub fn cerrar_aviso_huerfanas(&mut self) {
        self.aviso_huerfanas = None;
    }

    // ======================================================
    // Ajustes / Preferencias (Ctrl + p)
    // ======================================================

    pub fn abrir_preferencias(&mut self) {
        if self.titulo_bd.is_none() {
            return;
        }

        let preferencias = match database::leer_preferencias_editables() {
            Ok(preferencias) => preferencias,
            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al leer los ajustes: {}",
                    config::ICONO_ERROR,
                    e
                ));
                self.mensaje_solo = true;
                return;
            }
        };

        let campos = preferencias
            .into_iter()
            .map(|preferencia| {
                let nombre = preferencia.nombre.as_str();
                let largo = preferencia.valor.chars().count();

                let (maximo, solo_digitos) = if nombre == database::PARAM_BD_DESCRIPCION {
                    (FORMULARIO_BD_MAX_DESCRIPCION, false)
                } else if database::es_color(nombre) {
                    (AJUSTES_MAX_COLOR.max(largo), false)
                } else if database::rango_porcentaje(nombre).is_some() {
                    (AJUSTES_MAX_PORCENTAJE.max(largo), true)
                } else if nombre == database::PARAM_ANCHO_EDICION_NOTAS
                    || nombre == database::PARAM_ALTO_EDICION_NOTAS
                {
                    (AJUSTES_MAX_NUMERO.max(largo), true)
                } else {
                    (AJUSTES_MAX_VALOR.max(largo), false)
                };

                //
                //  En los porcentajes y tamaños, el cursor
                //  empieza en la primera posición.
                //
                let mut campo = CampoTexto::new(&preferencia.valor, maximo);

                if solo_digitos {
                    campo.inicio();
                }

                CampoAjuste {
                    solo_digitos,
                    campo,
                    nombre: preferencia.nombre,
                    descripcion: preferencia.descripcion,
                    original: preferencia.valor,
                }
            })
            .collect();

        self.ajustes = Some(Ajustes {
            campos,
            activo: 0,
            desplazamiento: 0,
            seguir_activo: true,
            selector_color: None,
            exportar: None,
        });
    }

    //
    // Tab / Shift + Tab / Enter en Ajustes: antes de salir
    // de un campo de números o de color se comprueba
    // (Ajustes::comprobar_al_salir); si no vale, el aviso va
    // a la línea inferior y el foco no se mueve.
    //
    pub fn cambiar_campo_ajustes(&mut self, adelante: bool) {
        let Some(ajustes) = self.ajustes.as_mut() else {
            return;
        };

        if let Err(motivo) = ajustes.comprobar_al_salir() {
            self.mensaje = Some(format!("{} {}", config::ICONO_ELIMINAR_RAMA, motivo));
            self.mensaje_solo = true;
            return;
        }

        if adelante {
            ajustes.siguiente();
        } else {
            ajustes.anterior();
        }
    }

    // ======================================================
    // Botones Exportar e Importar de Ajustes
    // ======================================================

    //
    // Botón Exportar: abre el panel con el nombre de la
    // base de datos activa como nombre del fichero.
    //
    pub fn abrir_exportar_ajustes(&mut self) {
        let Some(ajustes) = self.ajustes.as_mut() else {
            return;
        };

        let nombre = database::bd_activa()
            .map(|ruta| database::nombre_bd(&ruta))
            .unwrap_or_default();

        ajustes.exportar = Some(ExportarAjustes {
            nombre: CampoTexto::new(&nombre, EXPORTAR_MAX_NOMBRE),
            avisado: None,
        });
    }

    pub fn cerrar_exportar_ajustes(&mut self) {
        if let Some(ajustes) = self.ajustes.as_mut() {
            ajustes.exportar = None;
        }
    }

    //
    // Enter en "Exportar ajustes": comprueba el nombre y
    // los valores del panel (como Ctrl + a) y los escribe
    // en "nombre.sanConfig.json", en la carpeta de san (se
    // crea si no existe). Si el fichero ya existe, avisa;
    // con otro Enter lo sobrescribe.
    //
    pub fn exportar_ajustes(&mut self) {
        let Some(ajustes) = self.ajustes.as_mut() else {
            return;
        };

        let Some(dialogo) = ajustes.exportar.as_ref() else {
            return;
        };

        let nombre = dialogo.nombre.texto.trim().to_string();
        let sobrescribir = dialogo.avisado.as_deref() == Some(nombre.as_str());

        let error = if nombre.is_empty() {
            Some("El nombre del fichero no puede estar vacío.".to_string())
        } else if nombre.starts_with('.') {
            Some("El nombre del fichero no puede empezar por '.'.".to_string())
        } else {
            database::validar_nombre_fichero(&nombre).err()
        };

        if let Some(error) = error {
            self.mensaje = Some(format!("{} {}", config::ICONO_ELIMINAR_RAMA, error));
            self.mensaje_solo = true;
            return;
        }

        //
        // Un valor que no vale: se cierra el panel de
        // exportar y el foco va a él.
        //
        let valores = match ajustes.valores() {
            Ok(valores) => valores,
            Err((indice, motivo)) => {
                ajustes.exportar = None;
                ajustes.activo = indice;
                self.mensaje = Some(format!("{} {}", config::ICONO_ELIMINAR_RAMA, motivo));
                self.mensaje_solo = true;
                return;
            }
        };

        let ruta = database::ruta_ajustes(&nombre);
        let fichero = database::nombre_fichero(&ruta);

        if ruta.exists() && !sobrescribir {
            if let Some(dialogo) = ajustes.exportar.as_mut() {
                dialogo.avisado = Some(nombre.clone());
            }

            self.mensaje = Some(format!(
                "{} Ya existe '{}'. Pulsa Enter otra vez para sobrescribirlo.",
                config::ICONO_ELIMINAR_RAMA,
                fichero
            ));
            self.mensaje_solo = true;
            return;
        }

        match database::exportar_ajustes(&ruta, &valores) {
            Ok(()) => {
                ajustes.exportar = None;
                self.mensaje = Some(format!(
                    "{} Ajustes exportados a '{}'.",
                    config::ICONO_OK,
                    fichero
                ));
            }
            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al exportar los ajustes: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }

        self.mensaje_solo = true;
    }

    //
    // Botón Importar: abre el selector de ficheros con los
    // .sanConfig.json de la carpeta de san, con la fecha
    // del fichero y la carpeta donde está.
    //
    pub fn abrir_importar_ajustes(&mut self) {
        let bases: Vec<BdDisponible> = database::listar_ajustes_exportados()
            .into_iter()
            .map(|ruta| BdDisponible {
                fichero: database::nombre_fichero(&ruta),
                //
                // La carpeta, sin el nombre del fichero (ya
                // está en la lista).
                //
                descripcion: ruta
                    .parent()
                    .map(|carpeta| format!("\"{}\"", carpeta.display())),
                actualizada: database::fecha_fichero(&ruta),
                ruta,
            })
            .collect();

        let mut estado = ListState::default();
        estado.select((!bases.is_empty()).then_some(0));

        self.selector_bd = Some(SelectorBd {
            uso: UsoSelector::ImportarAjustes,
            bases,
            estado,
            filas: 1,
        });
    }

    //
    // Enter en el selector de ficheros de ajustes: lee el
    // elegido y pone sus valores en el panel (no se
    // guardan hasta Ctrl + a). Avisa si viene de otra
    // versión de san o si algún valor no valía (se deja el
    // que había).
    //
    pub fn importar_ajustes(&mut self) {
        let ruta = self.selector_bd.as_ref().and_then(|selector| {
            let posicion = selector.estado.selected()?;
            selector.bases.get(posicion).map(|fichero| fichero.ruta.clone())
        });

        let Some(ruta) = ruta else {
            return;
        };

        let Some(ajustes) = self.ajustes.as_mut() else {
            return;
        };

        let fichero = database::nombre_fichero(&ruta);

        let leidos = match database::leer_ajustes_exportados(&ruta) {
            Ok(leidos) => leidos,
            Err(e) => {
                self.mensaje = Some(format!(
                    "{} No se puede importar '{}': {}",
                    config::ICONO_ELIMINAR_RAMA,
                    fichero,
                    e
                ));
                self.mensaje_solo = true;
                return;
            }
        };

        let no_validos = ajustes.poner_importados(&leidos.valores);
        self.selector_bd = None;

        self.mensaje = Some(if leidos.version != config::VERSION_SAN {
            format!(
                "{} Importados de la versión {} de san. {} para aplicarlos.",
                config::ICONO_ELIMINAR_RAMA,
                if leidos.version.is_empty() { "?" } else { &leidos.version },
                teclas::APLICAR_AJUSTES.texto()
            )
        } else if no_validos > 0 {
            format!(
                "{} Importados; {} valor(es) no válidos se han ignorado. {} para aplicarlos.",
                config::ICONO_ELIMINAR_RAMA,
                no_validos,
                teclas::APLICAR_AJUSTES.texto()
            )
        } else {
            format!(
                "{} Ajustes importados de '{}'. {} para aplicarlos.",
                config::ICONO_OK,
                fichero,
                teclas::APLICAR_AJUSTES.texto()
            )
        });
        self.mensaje_solo = true;
    }

    pub fn cerrar_ajustes(&mut self) {
        self.ajustes = None;
    }

    //
    // Ctrl + a (Aplicar) en Ajustes: comprueba todos los
    // valores y, si valen, los guarda y aplica los nuevos
    // (colores, tamaños, línea superior). El panel sigue
    // abierto para ver los cambios; Esc lo cierra. Si
    // alguno no vale, el foco va a él y el motivo sale en
    // la línea inferior.
    //
    pub fn guardar_ajustes(&mut self) {
        let Some(ajustes) = self.ajustes.as_mut() else {
            return;
        };

        let valores = match ajustes.valores() {
            Ok(valores) => valores,
            Err((indice, motivo)) => {
                ajustes.activo = indice;
                self.mensaje = Some(format!("{} {}", config::ICONO_ELIMINAR_RAMA, motivo));
                self.mensaje_solo = true;
                return;
            }
        };

        if let Err(e) = database::guardar_preferencias(&valores) {
            self.mensaje = Some(format!(
                "{} Error al guardar los ajustes: {}",
                config::ICONO_ERROR,
                e
            ));
            self.mensaje_solo = true;
            return;
        }

        //
        // El panel sigue abierto, para ver los cambios en lo
        // que hay detrás: lo guardado pasa a ser el valor
        // original de cada campo, y los campos cuyo valor
        // ha cambiado al guardar (el complementario de una
        // pareja de porcentajes, espacios quitados...) se
        // ponen al día.
        //
        for (campo, (_, valor)) in ajustes.campos.iter_mut().zip(&valores) {
            if campo.campo.texto != *valor {
                let mut nuevo = CampoTexto::new(valor, campo.campo.maximo());

                if campo.solo_digitos {
                    nuevo.inicio();
                }

                campo.campo = nuevo;
            }

            campo.original = valor.clone();
        }

        if let Some(ruta) = database::bd_activa() {
            self.cargar_preferencias(&ruta);
        }

        self.actualizar_titulo_bd();

        if self.mensaje.is_none() {
            self.mensaje = Some(format!("{} Ajustes guardados.", config::ICONO_OK));
            self.mensaje_solo = true;
        }
    }

    // ======================================================
    // Nueva base de datos (Ctrl + n)
    // ======================================================

    pub fn abrir_nueva_bd(&mut self) {
        self.formulario_bd = Some(FormularioBd {
            nombre: CampoTexto::new("", FORMULARIO_BD_MAX_NOMBRE),
            descripcion: CampoTexto::new("", FORMULARIO_BD_MAX_DESCRIPCION),
            campo: CampoBd::Nombre,
        });
    }

    pub fn cerrar_formulario_bd(&mut self) {
        self.formulario_bd = None;
    }

    //
    // Crea la carpeta de SAN (si no existe) y la base de
    // datos, y la deja como activa. Si hay algún error la
    // ventana sigue abierta y se avisa en la línea
    // inferior.
    //
    pub fn aceptar_formulario_bd(&mut self) {
        let Some(dialogo) = self.formulario_bd.as_mut() else {
            return;
        };

        let nombre = dialogo.nombre.texto.trim().to_string();
        let descripcion = dialogo.descripcion.texto.trim().to_string();

        if nombre.is_empty() {
            self.mensaje = Some(format!(
                "{} El nombre del fichero no puede estar vacío.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            dialogo.campo = CampoBd::Nombre;
            return;
        }

        //
        // Un nombre que empieza por "." sería un fichero
        // oculto.
        //
        if nombre.starts_with('.') {
            self.mensaje = Some(format!(
                "{} El nombre de la base de datos no puede empezar por '.'.",
                config::ICONO_ERROR
            ));
            self.mensaje_solo = true;
            dialogo.campo = CampoBd::Nombre;
            return;
        }

        if let Err(e) = database::validar_nombre_fichero(&nombre) {
            self.mensaje = Some(format!("{} {}", config::ICONO_ELIMINAR_RAMA, e));
            self.mensaje_solo = true;
            dialogo.campo = CampoBd::Nombre;
            return;
        }

        if descripcion.is_empty() {
            self.mensaje = Some(format!(
                "{} La descripción no puede estar vacía.",
                config::ICONO_ERROR
            ));
            self.mensaje_solo = true;
            dialogo.campo = CampoBd::Descripcion;
            return;
        }

        let existe = database::listar_bd()
            .iter()
            .any(|ruta| database::nombre_bd(ruta).to_lowercase() == nombre.to_lowercase());

        if existe {
            self.mensaje = Some(format!(
                "{} Ya existe la base de datos '{}'.",
                config::ICONO_ELIMINAR_RAMA,
                nombre
            ));
            self.mensaje_solo = true;
            dialogo.campo = CampoBd::Nombre;
            return;
        }

        match database::crear_bd(&nombre, &descripcion) {

            Ok(ruta) => {
                self.formulario_bd = None;
                self.abrir_bd(&ruta);

                if self.mensaje.is_none() && self.aviso_bd.is_none() {
                    self.mensaje = Some(format!(
                        "{} Base de datos '{}' creada.",
                        config::ICONO_OK,
                        nombre
                    ));
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al crear la base de datos: {}",
                    config::ICONO_ERROR,
                    e
                ));
                self.mensaje_solo = true;
            }
        }
    }

    // ======================================================
    // Ratón
    // ======================================================

    //
    // Si hay abierta alguna ventana (o un modo, como mover
    // una nota o marcar notas) que se queda con las teclas.
    // Los resultados de la búsqueda van aparte.
    //
    fn hay_ventana(&self) -> bool {
        self.ayuda_visible
            || self.buscar.is_some()
            || self.aviso_bd.is_some()
            || self.aviso_huerfanas.is_some()
            || self.nueva_nota.is_some()
            || self.editar_titulo.is_some()
            || self.trasladar_rama.is_some()
            || self.mover_nota.is_some()
            || self.selector_bd.is_some()
            || self.ajustes.is_some()
            || self.formulario_bd.is_some()
            || self.exportar_rama.is_some()
            || self.eliminar_nota.is_some()
            || self.eliminar_rama.is_some()
            || self.formulario_rama.is_some()
            || self.marcar_notas.is_some()
    }

    //
    // Clic con el botón izquierdo en (columna, fila): el
    // panel pulsado recibe el enfoque, como con Tab. Con
    // una ventana abierta no hace nada. En los resultados
    // de la búsqueda, pasa de la lista a la nota y al revés.
    //
    pub fn clic(&mut self, columna: u16, fila: u16) {
        let punto = Position::new(columna, fila);

        if self.buscar.is_none() {
            if let Some(resultados) = self.resultados.as_mut() {
                if self.zonas.resultados_lista.contains(punto) {
                    resultados.en_nota = false;
                } else if self.zonas.resultados_nota.contains(punto) {
                    resultados.en_nota = true;
                }
                return;
            }
        }

        if self.resultados.is_some() || self.hay_ventana() {
            return;
        }

        let panel = if self.zonas.estructura.contains(punto) {
            PanelActivo::Estructura
        } else if self.zonas.notas.contains(punto) {
            PanelActivo::Notas
        } else if self.zonas.vista_nota.contains(punto) {
            PanelActivo::VistaNota
        } else {
            return;
        };

        if panel != self.panel_activo {
            self.panel_activo = panel;
            self.mostrar_nota_seleccionada();
        }
    }

    //
    // Rueda del ratón (`abajo`: hacia el usuario). Actúa
    // sobre lo que tiene el enfoque, esté donde esté el
    // ratón: la ventana abierta, si tiene scroll, o el panel
    // activo. En las listas mueve la selección una línea,
    // como ↑ / ↓; en los textos desplaza LINEAS_RUEDA
    // líneas. En las ventanas sin scroll no hace nada.
    //
    pub fn rueda(&mut self, abajo: bool) {
        let lineas = config::LINEAS_RUEDA;

        let texto = move |actual: usize| {
            if abajo { actual.saturating_add(lineas) } else { actual.saturating_sub(lineas) }
        };

        let lista = move |actual: usize| {
            if abajo { actual.saturating_add(1) } else { actual.saturating_sub(1) }
        };

        if self.ayuda_visible || self.buscar.is_some() {
            return;
        }

        if let Some(resultados) = self.resultados.as_ref() {
            if resultados.en_nota {
                self.mover_resultados(|actual, _, _| texto(actual));
            } else {
                self.mover_resultados(|actual, _, _| lista(actual));
            }
            return;
        }

        if self.aviso_bd.is_some() || self.aviso_huerfanas.is_some() {
            return;
        }

        //
        // Editor de la nota: se desplaza el texto sin mover
        // el cursor (el dibujo lo limita al final).
        //
        if let Some(nota) = self.nueva_nota.as_mut() {
            if nota.descartar.is_none() {
                nota.texto.seguir_cursor = false;
                nota.texto.desplazamiento = texto(nota.texto.desplazamiento);
            }
            return;
        }

        if self.editar_titulo.is_some() {
            return;
        }

        if let Some(dialogo) = self.trasladar_rama.as_mut() {
            if abajo { dialogo.abajo() } else { dialogo.arriba() }
            return;
        }

        if let Some(mover) = self.mover_nota.as_mut() {
            if abajo { mover.destinos.abajo() } else { mover.destinos.arriba() }
            return;
        }

        if let Some(selector) = self.selector_bd.as_mut() {
            selector.mover(if abajo { 1 } else { -1 });
            return;
        }

        //
        // Ajustes: se desplazan las filas sin cambiar de
        // campo. Con el selector de colores o Exportar
        // abiertos, nada.
        //
        if let Some(ajustes) = self.ajustes.as_mut() {
            if ajustes.selector_color.is_none() && ajustes.exportar.is_none() {
                ajustes.seguir_activo = false;
                ajustes.desplazamiento = texto(ajustes.desplazamiento);
            }
            return;
        }

        if self.formulario_bd.is_some()
            || self.exportar_rama.is_some()
            || self.eliminar_nota.is_some()
            || self.eliminar_rama.is_some()
            || self.formulario_rama.is_some()
        {
            return;
        }

        //
        // Paneles (también al marcar notas, donde ↑ / ↓
        // recorren Notas).
        //
        if self.panel_activo == PanelActivo::VistaNota {
            //
            // Como en el editor: se desplaza el texto sin
            // mover el cursor (el dibujo lo limita al final).
            //
            if let Some(vista) = self.nota_vista.as_mut() {
                vista.area.seguir_cursor = false;
                vista.area.desplazamiento = texto(vista.area.desplazamiento);
            }
        } else if abajo {
            self.mover_abajo();
        } else {
            self.mover_arriba();
        }
    }

    // ======================================================
    // Vista de la Nota en solo lectura (desde el
    // 18.12.2026): cursor y selección como en el editor,
    // pero sin poder cambiar nada. `accion` mueve el
    // cursor; con `extender` (Shift) se selecciona.
    // ======================================================

    pub fn mover_vista(&mut self, extender: bool, accion: impl FnOnce(&mut AreaTexto)) {
        let Some(vista) = self.nota_vista.as_mut() else {
            return;
        };

        let area = &mut vista.area;

        area.seguir_cursor = true;
        area.preparar_movimiento(extender);
        accion(area);
    }

    //
    // ↑ en la primera fila de "Vista de la Nota" (sin
    // Shift): sube al panel Notas. Devuelve true si lo ha
    // hecho.
    //
    pub fn subir_desde_vista(&mut self) -> bool {
        let Some(vista) = self.nota_vista.as_ref() else {
            return false;
        };

        let area = &vista.area;
        let filas = area.filas(area.ancho);
        let (fila_cursor, _) = area.posicion_cursor(&filas);

        if fila_cursor != 0 {
            return false;
        }

        self.panel_anterior();
        true
    }

    //
    // Ctrl + c en "Vista de la Nota": copia la selección;
    // sin selección copia la nota entera (punto 27 b).
    //
    pub fn copiar_vista(&mut self) {
        let Some(texto) = self.nota_vista.as_ref().map(|vista| {
            vista
                .area
                .texto_seleccionado()
                .unwrap_or_else(|| vista.area.texto())
        }) else {
            return;
        };

        let resultado = self
            .portapapeles()
            .and_then(|portapapeles| portapapeles.set_text(texto));

        if let Err(e) = resultado {
            self.error_portapapeles(e);
        }
    }

    pub fn siguiente_panel(&mut self) {
        self.panel_activo = match self.panel_activo {
            PanelActivo::Estructura => PanelActivo::Notas,
            PanelActivo::Notas => PanelActivo::VistaNota,
            PanelActivo::VistaNota => PanelActivo::Estructura,
        };
        self.mostrar_nota_seleccionada();
    }

    pub fn panel_anterior(&mut self) {
        self.panel_activo = match self.panel_activo {
            PanelActivo::Estructura => PanelActivo::VistaNota,
            PanelActivo::Notas => PanelActivo::Estructura,
            PanelActivo::VistaNota => PanelActivo::Notas,
        };
        self.mostrar_nota_seleccionada();
    }

    //
    // En el panel Notas, la nota seleccionada se ve en
    // "Vista de la Nota" sin pulsar Enter: al recibir el
    // enfoque y al moverse por la lista. Si ya es la que se
    // ve, no se vuelve a cargar (se conserva el scroll).
    //
    fn mostrar_nota_seleccionada(&mut self) {
        if self.panel_activo != PanelActivo::Notas {
            return;
        }

        let Some(id) = self
            .estado_notas
            .selected()
            .and_then(|posicion| self.notas.get(posicion))
            .map(|nota| nota.id_nota)
        else {
            return;
        };

        if self.nota_vista.as_ref().map(|vista| vista.id_nota) != Some(id) {
            self.mostrar_nota();
        }
    }

    // ======================================================
    // Navegación dentro del panel activo
    // ======================================================

    pub fn mover_arriba(&mut self) {
        self.desplazar(|actual, _| actual.saturating_sub(1));
    }

    pub fn mover_abajo(&mut self) {
        self.desplazar(|actual, _| actual.saturating_add(1));
    }

    pub fn mover_inicio(&mut self) {
        self.desplazar(|_, _| 0);
    }

    pub fn mover_fin(&mut self) {
        self.desplazar(|_, _| usize::MAX);
    }

    //
    // RePág / AvPág: tantas líneas como caben en el panel.
    //
    pub fn pagina_arriba(&mut self) {
        self.desplazar(|actual, filas| actual.saturating_sub(filas));
    }

    pub fn pagina_abajo(&mut self) {
        self.desplazar(|actual, filas| actual.saturating_add(filas));
    }

    //
    // Mueve la selección del panel activo (Estructura o
    // Notas) o el texto de "Vista de la Nota": `destino`
    // recibe la posición actual y las filas visibles del
    // panel.
    //
    fn desplazar(&mut self, destino: impl Fn(usize, usize) -> usize) {
        match self.panel_activo {

            PanelActivo::Estructura => {
                let actual = self.estado_arbol.selected().unwrap_or(0);
                self.seleccionar_rama(destino(actual, self.filas_estructura.max(1)));
            }

            PanelActivo::Notas => {
                let actual = self.estado_notas.selected().unwrap_or(0);
                self.seleccionar_nota(destino(actual, self.filas_notas.max(1)));
                self.mostrar_nota_seleccionada();
            }

            //
            // Vista de la Nota: las teclas mueven el cursor
            // (ver mover_vista); aquí no se llega.
            //
            PanelActivo::VistaNota => {}
        }
    }

    fn seleccionar_nota(&mut self, indice: usize) {
        if self.notas.is_empty() {
            self.estado_notas.select(None);
            return;
        }

        let ultimo = self.notas.len() - 1;

        self.estado_notas.select(Some(indice.min(ultimo)));
    }

    // ======================================================
    // Enter en Estructura: muestra en el panel Notas las
    // notas de la rama seleccionada (empieza seleccionada
    // la primera).
    // ======================================================

    // ======================================================
    // Enter: en Estructura carga las notas de la rama; en
    // Notas, la nota seleccionada en "Vista de la Nota".
    // ======================================================

    pub fn pulsar_enter(&mut self) {
        match self.panel_activo {
            PanelActivo::Estructura => self.mostrar_notas_rama(),
            PanelActivo::Notas => self.mostrar_nota(),
            PanelActivo::VistaNota => self.abrir_editar_nota(),
        }
    }

    fn mostrar_nota(&mut self) {
        let Some(nota) = self
            .estado_notas
            .selected()
            .and_then(|posicion| self.notas.get(posicion))
        else {
            return;
        };

        let id_nota = nota.id_nota;

        match tree::cargar_texto_nota(id_nota) {

            Ok(texto) => {
                self.nota_vista = Some(NotaVista::new(id_nota, texto));
            }

            Err(e) => {
                self.nota_vista = None;
                self.mensaje = Some(format!(
                    "{} Error al cargar la nota: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }
    }

    //
    // Desde "Vista de la Nota", Del y Ctrl + t actúan sobre
    // la nota que se ve: se selecciona también en Notas
    // para que se vea cuál es y para elegir la de encima
    // al eliminarla.
    //
    fn seleccionar_nota_vista(&mut self) {
        if self.panel_activo != PanelActivo::VistaNota {
            return;
        }

        let Some(id) = self.nota_vista.as_ref().map(|vista| vista.id_nota) else {
            return;
        };

        if let Some(posicion) = self.notas.iter().position(|nota| nota.id_nota == id) {
            self.estado_notas.select(Some(posicion));
        }
    }

    //
    // Nota sobre la que actúan Del y Ctrl + t (solo en Notas): en Notas la
    // seleccionada; en "Vista de la Nota", la que se ve.
    //
    fn nota_objetivo(&self) -> Option<&Nota> {
        match self.panel_activo {
            PanelActivo::Notas => self
                .estado_notas
                .selected()
                .and_then(|posicion| self.notas.get(posicion)),

            PanelActivo::VistaNota => self.nota_en_vista(),

            PanelActivo::Estructura => None,
        }
    }

    // Nota de `notas` cargada en "Vista de la Nota".
    pub fn nota_en_vista(&self) -> Option<&Nota> {
        let id = self.nota_vista.as_ref()?.id_nota;

        self.notas.iter().find(|nota| nota.id_nota == id)
    }

    pub fn mostrar_notas_rama(&mut self) {
        let Some(id) = self.rama_seleccionada() else {
            return;
        };

        self.nota_vista = None;
        self.rama_notas = Some(id);
        self.estado_notas = ListState::default();
        self.cargar_notas();
        self.seleccionar_nota(0);
    }

    //
    // Vuelve a leer las notas de `rama_notas`, conservando
    // la selección si se puede. Si la rama ya no existe
    // (borrada para siempre), se pasa a las notas de
    // 'root', empezando por la primera.
    //
    fn cargar_notas(&mut self) {
        let Some(mut id) = self.rama_notas else {
            return;
        };

        let existe = |id: i64| self.nodos_arbol.iter().any(|nodo| nodo.id_arbol == id);

        if !existe(id) {
            self.notas.clear();
            self.estado_notas = ListState::default();
            self.nota_vista = None;

            if !existe(tree::ID_ARBOL_ROOT) {
                self.rama_notas = None;
                return;
            }

            id = tree::ID_ARBOL_ROOT;
            self.rama_notas = Some(id);
        }

        match tree::cargar_notas(id) {

            Ok(notas) => self.notas = notas,

            Err(e) => {
                self.notas.clear();
                self.mensaje = Some(format!(
                    "{} Error al cargar las notas: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }

        let actual = self.estado_notas.selected().unwrap_or(0);
        self.seleccionar_nota(actual);

        if self.nota_en_vista().is_none() {
            self.nota_vista = None;
        }
    }

    fn seleccionar_rama(&mut self, indice: usize) {
        if self.visibles.is_empty() {
            self.estado_arbol.select(None);
            return;
        }

        let ultimo = self.visibles.len() - 1;

        self.estado_arbol.select(Some(indice.min(ultimo)));
    }

    // ======================================================
    // Contraer y expandir ramas (panel Estructura)
    // ======================================================

    pub fn expandir_rama(&mut self) {
        if let Some(id) = self.rama_seleccionada() {
            self.fijar_contraida(id, false);
            self.calcular_visibles();
        }
    }

    pub fn contraer_rama(&mut self) {
        if let Some(nodo) = self.nodo_seleccionado() {

            //
            // Una rama sin ramas por debajo no se contrae.
            //
            if !nodo.tiene_hijos {
                return;
            }

            let id = nodo.id_arbol;

            self.fijar_contraida(id, true);
            self.calcular_visibles();
        }
    }

    //
    // Cambia el estado de la rama en memoria y lo guarda
    // en TB_ARBOL.ESTADO_RAMA, solo si cambia.
    //
    fn fijar_contraida(&mut self, id: i64, contraida: bool) {
        let cambia = if contraida {
            self.contraidas.insert(id)
        } else {
            self.contraidas.remove(&id)
        };

        if !cambia {
            return;
        }

        if let Err(e) = tree::guardar_estado_rama(id, contraida) {
            self.mensaje = Some(format!(
                "{} Error al guardar el estado de la rama: {}",
                config::ICONO_ERROR,
                e
            ));
        }
    }

    //
    // Línea superior de la base de datos activa:
    //
    //   [notas.db] - [Descripción] - Últ. actualización dd.mm.yyyy hh:mm
    //
    // con "--" en lo que no se pueda leer.
    //
    fn actualizar_titulo_bd(&mut self) {
        let Some(ruta) = database::bd_activa() else {
            self.titulo_bd = None;
            return;
        };

        let descripcion = database::leer_descripcion(&ruta)
            .unwrap_or_else(|| "--".to_string());

        let actualizacion = database::leer_ultima_actualizacion(&ruta)
            .unwrap_or_else(|| "--".to_string());

        self.titulo_bd = Some(TituloBd {
            fichero: database::nombre_fichero(&ruta),
            descripcion,
            actualizacion,
        });
    }

    //
    // Si al cargar el árbol se han movido notas o ramas
    // huérfanas a 'Eliminadas', abre el aviso.
    //
    fn avisar_huerfanas(&mut self, reasignadas: &NotasReasignadas) {
        if reasignadas.notas_a_eliminadas == 0
            && reasignadas.ramas_a_eliminadas == 0
        {
            return;
        }

        let nombre = database::bd_activa()
            .map(|ruta| database::nombre_fichero(&ruta))
            .unwrap_or_default();

        self.aviso_huerfanas = Some(AvisoHuerfanas {
            nombre,
            notas: reasignadas.notas_a_eliminadas,
            ramas: reasignadas.ramas_a_eliminadas,
        });
    }

    // Espacio: alterna entre contraída y desplegada.
    pub fn alternar_rama(&mut self) {
        if let Some(id) = self.rama_seleccionada() {
            if self.contraidas.contains(&id) {
                self.expandir_rama();
            } else {
                self.contraer_rama();
            }
        }
    }

    // ======================================================
    // Añadir rama (tecla Ins, panel Estructura)
    // ======================================================

    pub fn abrir_nueva_rama(&mut self) {
        let Some(nodo) = self.nodo_seleccionado() else {
            return;
        };

        //
        // Ni en 'Eliminadas' ni en ninguna rama que esté
        // dentro de ella (la papelera).
        //
        if nodo.es_eliminadas || nodo.en_eliminadas {
            self.mensaje = Some(format!(
                "{} No se pueden añadir ramas en la papelera.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        self.formulario_rama = Some(FormularioRama {
            modo: ModoRama::Nueva {
                id_padre: nodo.id_arbol,
            },
            icono: CampoTexto::new(
                config::ICONO_RAMA_NUEVA,
                FORMULARIO_RAMA_MAX_ICONO,
            ),
            nombre: CampoTexto::new("", FORMULARIO_RAMA_MAX_NOMBRE),
            campo: CampoRama::Nombre,
        });
    }

    // ======================================================
    // Editar rama (Ctrl + r, panel Estructura)
    // ======================================================

    // ======================================================
    // Exportar rama (Ctrl + e en Estructura): ver
    // ExportarRama y tree::exportar_rama. 'Eliminadas' y
    // lo que hay en ella no se exporta.
    // ======================================================

    pub fn abrir_exportar_rama(&mut self) {
        let Some(nodo) = self.nodo_seleccionado() else {
            return;
        };

        if nodo.es_eliminadas || nodo.en_eliminadas {
            self.mensaje = Some(format!(
                "{} No se pueden exportar ramas de la papelera.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        //
        // El nombre de la rama, sin los caracteres que no
        // valen en un nombre de fichero. Con 'root', el de
        // la base de datos activa.
        //
        let base = if nodo.id_arbol == tree::ID_ARBOL_ROOT {
            database::bd_activa()
                .map(|ruta| database::nombre_bd(&ruta))
                .unwrap_or_else(|| nodo.texto.clone())
        } else {
            nodo.texto.clone()
        };

        //
        // Sin puntos ni espacios al principio ni al final
        // ("Recetas." -> "Recetas"): el nombre ya lleva la
        // extensión detrás.
        //
        let limpio = |texto: &str| -> String {
            texto
                .trim_matches(|c: char| c == '.' || c.is_whitespace())
                .to_string()
        };

        let nombre: String = limpio(
            &limpio(
                &base
                    .chars()
                    .filter(|c| !c.is_control() && !database::CARACTERES_PROHIBIDOS.contains(*c))
                    .collect::<String>(),
            )
            .chars()
            .take(EXPORTAR_MAX_NOMBRE)
            .collect::<String>(),
        );

        self.exportar_rama = Some(ExportarRama {
            id_arbol: nodo.id_arbol,
            rama: nodo.texto.clone(),
            nombre: CampoTexto::new(&nombre, EXPORTAR_MAX_NOMBRE),
            avisado: None,
        });
    }

    pub fn cerrar_exportar_rama(&mut self) {
        self.exportar_rama = None;
    }

    //
    // Enter en "Exportar rama": comprueba el nombre y
    // escribe "nombre.san.json" en la carpeta de san. Si el
    // fichero ya existe, avisa; con otro Enter lo
    // sobrescribe.
    //
    pub fn exportar_rama(&mut self) {
        let Some(dialogo) = self.exportar_rama.as_mut() else {
            return;
        };

        let nombre = dialogo.nombre.texto.trim().to_string();
        let sobrescribir = dialogo.avisado.as_deref() == Some(nombre.as_str());

        let error = if nombre.is_empty() {
            Some("El nombre del fichero no puede estar vacío.".to_string())
        } else if nombre.starts_with('.') {
            Some("El nombre del fichero no puede empezar por '.'.".to_string())
        } else {
            database::validar_nombre_fichero(&nombre).err()
        };

        if let Some(error) = error {
            self.mensaje = Some(format!("{} {}", config::ICONO_ELIMINAR_RAMA, error));
            self.mensaje_solo = true;
            return;
        }

        let ruta = config::obtener_ruta_san()
            .join(format!("{}{}", nombre, config::RAMA_EXTENSION));
        let fichero = database::nombre_fichero(&ruta);

        if ruta.exists() && !sobrescribir {
            dialogo.avisado = Some(nombre.clone());

            self.mensaje = Some(format!(
                "{} Ya existe '{}'. Pulsa Enter otra vez para sobrescribirlo.",
                config::ICONO_ELIMINAR_RAMA,
                fichero
            ));
            self.mensaje_solo = true;
            return;
        }

        let id_arbol = dialogo.id_arbol;
        let rama = dialogo.rama.clone();

        match tree::exportar_rama(id_arbol, &ruta) {
            Ok((ramas, notas)) => {
                self.exportar_rama = None;
                self.mensaje = Some(format!(
                    "{} Rama '{}' exportada a '{}' ({} y {}).",
                    config::ICONO_OK,
                    rama,
                    fichero,
                    contar(ramas, "rama", "ramas"),
                    contar(notas, "nota", "notas"),
                ));
            }
            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al exportar la rama: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }

        self.mensaje_solo = true;
    }

    // ======================================================
    // Importar rama (Ctrl + l en Estructura): abre el
    // selector de ficheros con los .san.json de la carpeta
    // de san (como Importar en Ajustes). Con Enter, el
    // elegido se importa dentro de la rama seleccionada
    // (tree::importar_rama). En 'Eliminadas' y en lo que
    // hay en ella no se importa.
    // ======================================================

    pub fn abrir_importar_rama(&mut self) {
        let Some(nodo) = self.nodo_seleccionado() else {
            return;
        };

        if nodo.es_eliminadas || nodo.en_eliminadas {
            self.mensaje = Some(format!(
                "{} No se puede importar en la papelera.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        let id_destino = nodo.id_arbol;

        let bases: Vec<BdDisponible> = database::listar_ficheros(config::RAMA_EXTENSION)
            .into_iter()
            .map(|ruta| BdDisponible {
                fichero: database::nombre_fichero(&ruta),
                descripcion: ruta
                    .parent()
                    .map(|carpeta| format!("\"{}\"", carpeta.display())),
                actualizada: database::fecha_fichero(&ruta),
                ruta,
            })
            .collect();

        let mut estado = ListState::default();
        estado.select((!bases.is_empty()).then_some(0));

        self.selector_bd = Some(SelectorBd {
            uso: UsoSelector::ImportarRama(id_destino),
            bases,
            estado,
            filas: 1,
        });
    }

    //
    // Enter en el selector de ramas exportadas.
    //
    pub fn importar_rama(&mut self, id_destino: i64) {
        let ruta = self.selector_bd.as_ref().and_then(|selector| {
            let posicion = selector.estado.selected()?;
            selector.bases.get(posicion).map(|fichero| fichero.ruta.clone())
        });

        let Some(ruta) = ruta else {
            return;
        };

        let fichero = database::nombre_fichero(&ruta);

        let destino = self
            .nodos_arbol
            .iter()
            .find(|nodo| nodo.id_arbol == id_destino)
            .map(|nodo| nodo.texto.clone())
            .unwrap_or_default();

        match tree::importar_rama(&ruta, id_destino) {
            Ok(importada) => {
                self.selector_bd = None;

                //
                // Se abren el destino y sus antecesores para
                // que se vea lo importado; las ramas
                // importadas conservan su estado.
                //
                let mut indice = self.nodos_arbol.iter().position(|nodo| nodo.id_arbol == id_destino);

                while let Some(i) = indice {
                    self.fijar_contraida(self.nodos_arbol[i].id_arbol, false);
                    indice = self.padre(i);
                }

                if let Ok(contraidas) = tree::leer_contraidas() {
                    self.contraidas = contraidas;
                }

                self.recargar_arbol(importada.id_arbol);

                if self.mensaje.is_none() {
                    let cuantas = format!(
                        "{} y {}",
                        contar(importada.ramas, "rama", "ramas"),
                        contar(importada.notas, "nota", "notas"),
                    );

                    self.mensaje = Some(format!(
                        "{} Rama '{}' importada en '{}' ({}).",
                        config::ICONO_OK,
                        importada.nombre,
                        destino,
                        cuantas
                    ));
                }
            }

            //
            // No se ha importado nada: el selector sigue
            // abierto.
            //
            Err(e) => {
                self.mensaje = Some(format!(
                    "{} No se puede importar '{}': {}",
                    config::ICONO_ELIMINAR_RAMA,
                    fichero,
                    e
                ));
            }
        }

        self.mensaje_solo = true;
    }

    pub fn abrir_editar_rama(&mut self) {
        let Some(nodo) = self.nodo_seleccionado() else {
            return;
        };

        //
        // 'root' y 'Eliminadas' conservan siempre su nombre
        // original.
        //
        if nodo.id_arbol == tree::ID_ARBOL_ROOT || nodo.es_eliminadas {
            self.mensaje = Some(format!(
                "{} La rama '{}' no se puede renombrar.",
                config::ICONO_ELIMINAR_RAMA,
                nodo.texto
            ));
            self.mensaje_solo = true;
            return;
        }

        self.formulario_rama = Some(FormularioRama {
            modo: ModoRama::Editar {
                id_arbol: nodo.id_arbol,
            },
            icono: CampoTexto::new(
                &nodo.icono,
                FORMULARIO_RAMA_MAX_ICONO,
            ),
            nombre: CampoTexto::new(
                &nodo.texto,
                FORMULARIO_RAMA_MAX_NOMBRE,
            ),
            campo: CampoRama::Nombre,
        });
    }

    pub fn cerrar_formulario_rama(&mut self) {
        self.formulario_rama = None;
    }

    //
    // Si hay algún error la ventana sigue abierta y se
    // avisa en la línea inferior. Si todo va bien se
    // cierra, se recarga el árbol y queda seleccionada la
    // rama añadida o editada (al añadir, además, se
    // despliega la rama padre).
    //
    pub fn aceptar_formulario_rama(&mut self) {
        let Some(dialogo) = self.formulario_rama.as_mut() else {
            return;
        };

        let Some(icono) = tree::normalizar_icono(&dialogo.icono.texto) else {
            self.mensaje = Some(format!(
                "{} Código de icono no válido (ejemplo: {}).",
                config::ICONO_ERROR,
                config::ICONO_RAMA_NUEVA
            ));
            dialogo.campo = CampoRama::Icono;
            return;
        };

        let nombre = dialogo.nombre.texto.trim().to_string();

        if nombre.is_empty() {
            self.mensaje = Some(format!(
                "{} El nombre de la rama no puede estar vacío.",
                config::ICONO_ERROR
            ));
            dialogo.campo = CampoRama::Nombre;
            return;
        }

        let resultado = match &dialogo.modo {

            ModoRama::Nueva { id_padre } => {
                tree::insertar_rama(*id_padre, &icono, &nombre)
            }

            ModoRama::Editar { id_arbol } => {
                tree::modificar_rama(*id_arbol, &icono, &nombre)
                    .map(|()| *id_arbol)
            }
        };

        match resultado {

            Ok(id_rama) => {
                let accion = match dialogo.modo {
                    ModoRama::Nueva { id_padre } => {
                        self.fijar_contraida(id_padre, false);
                        "añadida"
                    }
                    ModoRama::Editar { .. } => "renombrada",
                };

                self.formulario_rama = None;
                self.recargar_arbol(id_rama);

                if self.mensaje.is_none() {
                    self.mensaje = Some(format!(
                        "{} Rama '{}' {}.",
                        config::ICONO_OK,
                        nombre,
                        accion
                    ));
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al guardar la rama: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }
    }

    // ======================================================
    // Eliminar rama (tecla Del, panel Estructura)
    // ======================================================

    pub fn abrir_eliminar_rama(&mut self) {
        let Some(nodo) = self.nodo_seleccionado() else {
            return;
        };

        //
        // 'root' y 'Eliminadas' (la papelera) están
        // protegidas: se reconocen por su ID, no por su
        // nombre, que puede cambiarse.
        //
        let aviso = if nodo.id_arbol == tree::ID_ARBOL_ROOT || nodo.es_eliminadas {
            Some(format!("La rama '{}' no se puede eliminar.", nodo.texto))
        } else {
            None
        };

        if let Some(aviso) = aviso {
            self.mensaje = Some(format!(
                "{} {}",
                config::ICONO_ELIMINAR_RAMA,
                aviso
            ));
            self.mensaje_solo = true;
            return;
        }

        let id_arbol = nodo.id_arbol;
        let texto = nodo.texto.clone();
        let permanente = nodo.en_eliminadas;

        let id_anterior = self
            .estado_arbol
            .selected()
            .and_then(|posicion| posicion.checked_sub(1))
            .and_then(|posicion| self.visibles.get(posicion))
            .map(|&indice| self.nodos_arbol[indice].id_arbol);

        self.eliminar_rama = Some(EliminarRama {
            id_arbol,
            texto,
            id_anterior,
            aceptar: false,
            permanente,
        });
    }

    pub fn cerrar_eliminar_rama(&mut self) {
        self.eliminar_rama = None;
    }

    // ======================================================
    // Del en el panel Notas: abre "Eliminar nota" para la
    // nota seleccionada. Sin nota seleccionada no hace nada.
    // ======================================================

    pub fn abrir_eliminar_nota(&mut self) {
        self.seleccionar_nota_vista();

        let Some(nota) = self.nota_objetivo() else {
            return;
        };

        let id_nota = nota.id_nota;
        let titulo = nota.titulo.clone();

        let permanente = self.notas_en_papelera();

        self.eliminar_nota = Some(EliminarNota {
            id_nota,
            titulo,
            varias: Vec::new(),
            aceptar: false,
            permanente,
        });
    }

    //
    // Si la rama de las notas está en la papelera, el
    // borrado es definitivo.
    //
    pub fn notas_en_papelera(&self) -> bool {
        self.rama_notas.is_some_and(|id| {
            self.nodos_arbol
                .iter()
                .find(|nodo| nodo.id_arbol == id)
                .is_some_and(|nodo| nodo.es_eliminadas || nodo.en_eliminadas)
        })
    }

    pub fn cerrar_eliminar_nota(&mut self) {
        self.eliminar_nota = None;
    }

    //
    // Enter: ejecuta el botón seleccionado. Después queda
    // seleccionada la primera nota y se ve en "Vista de la
    // Nota"; si no quedan notas, la vista se vacía.
    //
    pub fn confirmar_eliminar_nota(&mut self) {
        let Some(dialogo) = self.eliminar_nota.take() else {
            return;
        };

        if !dialogo.aceptar {
            return;
        }

        //
        // Una sola nota (Del) o las marcadas (Shift + Del).
        // Aceptado, se sale del selector.
        //
        let ids = if !dialogo.varias.is_empty() {
            dialogo.varias.clone()
        } else {
            vec![dialogo.id_nota]
        };

        self.marcar_notas = None;

        let plural = ids.len() > 1;
        let terminacion = if plural { "s" } else { "" };

        let (resultado, hecho) = if dialogo.permanente {
            (
                tree::borrar_notas_permanente(&ids),
                format!("eliminada{} de forma permanente", terminacion),
            )
        } else {
            (
                tree::eliminar_notas(&ids),
                format!("movida{} a '{}'", terminacion, tree::TEXTO_RAMA_ELIMINADAS),
            )
        };

        match resultado {

            Ok(()) => {
                if self
                    .nota_vista
                    .as_ref()
                    .is_some_and(|nota| ids.contains(&nota.id_nota))
                {
                    self.nota_vista = None;
                }

                self.estado_notas.select(Some(0));

                //
                // Se recarga el árbol (cambia el número de
                // notas de las ramas y puede aparecer
                // 'Eliminadas') sin mover su selección.
                //
                let id_seleccionada = self
                    .estado_arbol
                    .selected()
                    .and_then(|posicion| self.visibles.get(posicion))
                    .map(|&indice| self.nodos_arbol[indice].id_arbol);

                match id_seleccionada {
                    Some(id) => self.recargar_arbol(id),
                    None => self.cargar_notas(),
                }

                //
                // La primera nota que queda se ve en "Vista
                // de la Nota" (como si se pulsara Enter).
                //
                self.seleccionar_nota(0);
                self.mostrar_nota();

                //
                // Sin notas que mostrar, el foco pasa a
                // Estructura.
                //
                if self.notas.is_empty() {
                    self.panel_activo = PanelActivo::Estructura;
                }

                if self.mensaje.is_none() {
                    self.mensaje = Some(if plural {
                        format!("{} {} notas {}.", config::ICONO_OK, ids.len(), hecho)
                    } else {
                        format!("{} Nota '{}' {}.", config::ICONO_OK, dialogo.titulo, hecho)
                    });
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al eliminar la nota: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }
    }

    //
    // Enter: ejecuta el botón seleccionado.
    //
    pub fn confirmar_eliminar_rama(&mut self) {
        let Some(dialogo) = self.eliminar_rama.take() else {
            return;
        };

        if !dialogo.aceptar {
            return;
        }

        //
        // Fuera de la papelera se mueve a ella; dentro, se
        // borra de forma permanente.
        //
        let (resultado, hecho) = if dialogo.permanente {
            (
                tree::borrar_rama_permanente(dialogo.id_arbol),
                "eliminada de forma permanente".to_string(),
            )
        } else {
            (
                tree::eliminar_rama(dialogo.id_arbol),
                format!("movida a '{}'", tree::TEXTO_RAMA_ELIMINADAS),
            )
        };

        match resultado {

            Ok(()) => {
                self.fijar_contraida(dialogo.id_arbol, false);
                self.recargar_arbol(
                    dialogo.id_anterior.unwrap_or(tree::ID_ARBOL_ROOT)
                );

                if self.mensaje.is_none() {
                    self.mensaje = Some(format!(
                        "{} Rama '{}' {}.",
                        config::ICONO_OK,
                        dialogo.texto,
                        hecho
                    ));
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al eliminar la rama: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }
    }

    // ======================================================
    // Trasladar rama (Ctrl + t)
    // ======================================================

    pub fn abrir_trasladar_rama(&mut self) {
        self.abrir_destino_rama(false);
    }

    // ======================================================
    // Duplicar rama (Ctrl + d): mismo panel "Destino" que
    // al trasladar, con los mismos destinos posibles.
    // ======================================================

    pub fn abrir_duplicar_rama(&mut self) {
        self.abrir_destino_rama(true);
    }

    fn abrir_destino_rama(&mut self, duplicar: bool) {
        let accion = if duplicar { "duplicar" } else { "trasladar" };

        let Some(posicion) = self.estado_arbol.selected() else {
            return;
        };

        if self.panel_activo != PanelActivo::Estructura {
            return;
        }

        let Some(&origen) = self.visibles.get(posicion) else {
            return;
        };

        let nodo = &self.nodos_arbol[origen];

        if nodo.id_arbol == tree::ID_ARBOL_ROOT || nodo.es_eliminadas {
            self.mensaje = Some(format!(
                "{} La rama '{}' no se puede {}.",
                config::ICONO_ELIMINAR_RAMA,
                nodo.texto,
                accion
            ));
            self.mensaje_solo = true;
            return;
        }

        let id_arbol = nodo.id_arbol;
        let texto = nodo.texto.clone();
        let nivel_origen = nodo.nivel;

        let padre = self.padre(origen);

        //
        // La rama trasladada y sus descendientes ocupan, en
        // preorden, de `origen` hasta antes de `fin_origen`
        // (la siguiente con el mismo nivel o menos).
        //
        let fin_origen = self.nodos_arbol[origen + 1..]
            .iter()
            .position(|n| n.nivel <= nivel_origen)
            .map(|p| origen + 1 + p)
            .unwrap_or(self.nodos_arbol.len());

        let mut lineas = Vec::new();
        let mut validas = Vec::new();

        //
        // Árbol completo (sin tener en cuenta las ramas
        // contraídas), sin los destinos imposibles.
        //
        for (indice, nodo) in self.nodos_arbol.iter().enumerate() {

            if nodo.en_eliminadas
                || nodo.es_eliminadas
                || (origen..fin_origen).contains(&indice)
            {
                continue;
            }

            lineas.push(indice);
            validas.push(Some(indice) != padre);
        }

        if !validas.iter().any(|&v| v) {
            self.mensaje = Some(format!(
                "{} No hay ningún destino posible para la rama '{}'.",
                config::ICONO_ELIMINAR_RAMA,
                texto
            ));
            self.mensaje_solo = true;
            return;
        }

        let mut dialogo = TrasladarRama {
            id_arbol,
            texto,
            duplicar,
            lineas,
            validas,
            estado: ListState::default(),
            filas: 1,
        };

        dialogo.inicio();

        self.trasladar_rama = Some(dialogo);
    }

    pub fn cerrar_trasladar_rama(&mut self) {
        self.trasladar_rama = None;
    }

    //
    // Enter en el panel Destino: traslada la rama, despliega
    // el destino (y sus antecesores) y la deja seleccionada
    // en su nuevo sitio.
    //
    pub fn confirmar_trasladar_rama(&mut self) {
        let Some(dialogo) = self.trasladar_rama.as_ref() else {
            return;
        };

        let Some(indice_destino) = dialogo.destino() else {
            return;
        };

        let id_arbol = dialogo.id_arbol;
        let texto = dialogo.texto.clone();
        let duplicar = dialogo.duplicar;

        let id_destino = self.nodos_arbol[indice_destino].id_arbol;
        let texto_destino = self.nodos_arbol[indice_destino].texto.clone();

        self.trasladar_rama = None;

        if duplicar {
            self.duplicar_rama(id_arbol, &texto, indice_destino, &texto_destino);
            return;
        }

        match tree::trasladar_rama(id_arbol, id_destino) {

            Ok(()) => {
                let mut indice = Some(indice_destino);

                while let Some(i) = indice {
                    self.fijar_contraida(self.nodos_arbol[i].id_arbol, false);
                    indice = self.padre(i);
                }

                self.recargar_arbol(id_arbol);

                if self.mensaje.is_none() {
                    self.mensaje = Some(format!(
                        "{} Rama '{}' trasladada a '{}'.",
                        config::ICONO_OK,
                        texto,
                        texto_destino
                    ));
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al trasladar la rama: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }
    }

    //
    // Enter en el panel Destino al duplicar: copia la rama
    // con todo lo que cuelga de ella dentro del destino,
    // despliega el destino (y sus antecesores) y deja
    // seleccionada la copia.
    //
    fn duplicar_rama(
        &mut self,
        id_arbol: i64,
        texto: &str,
        indice_destino: usize,
        texto_destino: &str,
    ) {
        let id_destino = self.nodos_arbol[indice_destino].id_arbol;

        match tree::duplicar_rama(id_arbol, id_destino) {

            Ok(id_copia) => {
                let mut indice = Some(indice_destino);

                while let Some(i) = indice {
                    self.fijar_contraida(self.nodos_arbol[i].id_arbol, false);
                    indice = self.padre(i);
                }

                self.recargar_arbol(id_copia);

                if self.mensaje.is_none() {
                    self.mensaje = Some(format!(
                        "{} Rama '{}' duplicada en '{}'.",
                        config::ICONO_OK,
                        texto,
                        texto_destino
                    ));
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al duplicar la rama: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }
    }

    // ======================================================
    // F8: abre la ventana "Buscar" con la última búsqueda
    // seleccionada (escribir la sustituye). Solo con una
    // base abierta.
    // ======================================================

    pub fn abrir_buscar(&mut self) {
        if self.titulo_bd.is_none() {
            return;
        }

        let mut texto = CampoTexto::new(&self.ultima_busqueda, BUSCAR_MAX_TEXTO);
        texto.seleccionar_todo();

        self.buscar = Some(Buscar { texto });
    }

    pub fn cerrar_buscar(&mut self) {
        self.buscar = None;
    }

    //
    // Enter en "Buscar". Sin texto no hace nada; sin
    // resultados avisa y la ventana sigue abierta.
    //
    pub fn confirmar_buscar(&mut self) {
        let Some(buscar) = self.buscar.as_ref() else {
            return;
        };

        let buscado = buscar.texto.texto.trim().to_string();

        if buscado.is_empty() {
            return;
        }

        self.ultima_busqueda = buscado.clone();

        let notas = match tree::buscar_notas(&buscado) {
            Ok(notas) => notas,

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al buscar: {}",
                    config::ICONO_ERROR,
                    e
                ));
                self.mensaje_solo = true;
                return;
            }
        };

        if notas.is_empty() {
            self.mensaje = Some(format!(
                "{} No se ha encontrado ninguna nota con '{}'.",
                config::ICONO_ELIMINAR_RAMA,
                buscado
            ));
            self.mensaje_solo = true;
            return;
        }

        self.buscar = None;

        self.resultados = Some(Resultados {
            notas,
            estado: ListState::default(),
            filas: 1,
            vista: None,
            en_nota: false,
        });

        self.seleccionar_resultado(0);
    }

    //
    // Selecciona el resultado `indice` (limitado a la
    // lista) y carga su texto.
    //
    pub fn seleccionar_resultado(&mut self, indice: usize) {
        let Some(resultados) = self.resultados.as_mut() else {
            return;
        };

        if resultados.notas.is_empty() {
            return;
        }

        let indice = indice.min(resultados.notas.len() - 1);
        let id_nota = resultados.notas[indice].nota.id_nota;

        if resultados.estado.selected() == Some(indice) && resultados.vista.is_some() {
            return;
        }

        resultados.estado.select(Some(indice));

        match tree::cargar_texto_nota(id_nota) {
            Ok(texto) => {
                resultados.vista = Some(NotaVista::new(id_nota, texto));
            }

            Err(e) => {
                resultados.vista = None;
                self.mensaje = Some(format!(
                    "{} Error al cargar la nota: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }
    }

    //
    // Teclas de movimiento en los resultados: en la lista
    // cambian de nota; en la nota, desplazan el texto.
    // `destino` recibe la posición actual, las filas
    // visibles y el máximo.
    //
    pub fn mover_resultados(&mut self, destino: impl Fn(usize, usize, usize) -> usize) {
        let Some(resultados) = self.resultados.as_mut() else {
            return;
        };

        if resultados.en_nota {
            if let Some(vista) = resultados.vista.as_mut() {
                let maximo = vista.desplazamiento_maximo();
                vista.desplazamiento =
                    destino(vista.desplazamiento, vista.filas.max(1), maximo).min(maximo);
            }
            return;
        }

        let actual = resultados.estado.selected().unwrap_or(0);
        let ultimo = resultados.notas.len().saturating_sub(1);
        let nuevo = destino(actual, resultados.filas.max(1), ultimo);

        self.seleccionar_resultado(nuevo);
    }

    // Tab: de la lista a la nota y al revés.
    pub fn cambiar_panel_resultados(&mut self) {
        if let Some(resultados) = self.resultados.as_mut() {
            resultados.en_nota = !resultados.en_nota;
        }
    }

    // Esc: vuelve a la pantalla normal tal como estaba.
    pub fn cerrar_resultados(&mut self) {
        self.resultados = None;
    }

    //
    // Rama completa de `id_arbol` desde 'root', cada rama
    // con su icono delante ("🌳 root / 📂 Proyectos"), con el
    // separador de rutas del sistema (" / " en Linux,
    // " \ " en Windows), con un espacio a cada lado.
    //
    pub fn ruta_rama(&self, id_arbol: i64) -> String {
        let Some(mut indice) = self.nodos_arbol.iter().position(|nodo| nodo.id_arbol == id_arbol) else {
            return String::new();
        };

        let parte = |nodo: &NodoArbol| {
            format!("{} {}", tree::unicode_a_caracter(&nodo.icono), nodo.texto)
        };

        let mut partes = vec![parte(&self.nodos_arbol[indice])];

        while let Some(padre) = self.padre(indice) {
            partes.push(parte(&self.nodos_arbol[padre]));
            indice = padre;
        }

        partes.reverse();
        partes.join(&format!(" {} ", std::path::MAIN_SEPARATOR))
    }

    //
    // Enter en los resultados: cierra la búsqueda y va a
    // la nota en la pantalla normal: despliega su rama (y
    // sus antecesores), la selecciona, muestra sus notas
    // con la nota seleccionada y la abre en "Vista de la
    // Nota". El foco queda en Notas.
    //
    pub fn ir_a_resultado(&mut self) {
        let Some(resultados) = self.resultados.take() else {
            return;
        };

        let Some(encontrada) = resultados.seleccionada() else {
            return;
        };

        let id_arbol = encontrada.id_arbol;
        let id_nota = encontrada.nota.id_nota;

        let Some(indice_rama) = self.nodos_arbol.iter().position(|nodo| nodo.id_arbol == id_arbol) else {
            return;
        };

        let mut indice = self.padre(indice_rama);

        while let Some(i) = indice {
            self.fijar_contraida(self.nodos_arbol[i].id_arbol, false);
            indice = self.padre(i);
        }

        self.calcular_visibles();

        if let Some(posicion) = self.visibles.iter().position(|&i| i == indice_rama) {
            self.estado_arbol.select(Some(posicion));
        }

        self.rama_notas = Some(id_arbol);
        self.estado_notas = ListState::default();
        self.nota_vista = None;
        self.marcar_notas = None;
        self.cargar_notas();

        if let Some(posicion) = self.notas.iter().position(|nota| nota.id_nota == id_nota) {
            self.seleccionar_nota(posicion);
        }

        self.mostrar_nota();
        self.panel_activo = PanelActivo::Notas;
    }

    // ======================================================
    // Marcar varias notas (ver MarcarNotas). Sin notas en
    // la rama no hace nada, ni avisa; con una sola, abre
    // directamente "Eliminar nota" o "Destino".
    // ======================================================

    pub fn abrir_marcar_notas(&mut self, accion: AccionMarcar) {
        if self.panel_activo != PanelActivo::Notas || self.notas.is_empty() {
            return;
        }

        //
        // En la papelera no se duplica, como con Ctrl + d.
        //
        if accion == AccionMarcar::Duplicar && self.notas_en_papelera() {
            self.mensaje = Some(format!(
                "{} No se pueden duplicar notas en la papelera.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        //
        // Con una sola nota en la rama no hace falta el
        // selector: se actúa como con una nota (Del o
        // Ctrl + t).
        //
        if self.notas.len() == 1 {
            match accion {
                AccionMarcar::Borrar => self.abrir_eliminar_nota(),
                AccionMarcar::Trasladar => self.abrir_mover_nota(),
                AccionMarcar::Duplicar => self.duplicar_nota(),
            }

            return;
        }

        if self.estado_notas.selected().is_none() {
            self.estado_notas.select(Some(0));
        }

        self.marcar_notas = Some(MarcarNotas {
            accion: Some(accion),
            marcadas: HashSet::new(),
        });
    }

    //
    // Shift + Inicio / Fin / ↑ / ↓ invierten la marca de
    // las notas que recorren (marcada → sin marcar y al
    // revés) y la selección pasa a la nota de destino. Si
    // no se estaba marcando, entran en el selector sin
    // acción.
    //   - Inicio / Fin: todo el tramo desde la seleccionada
    //     hasta la primera / la última, ambas incluidas.
    //   - ↑ / ↓: solo la nota de la que se sale (así, al
    //     seguir pulsando, cada nota cambia una vez). En la
    //     primera / la última, como no hay a dónde ir, se
    //     invierte ella.
    //
    pub fn marcar_hasta_inicio(&mut self) {
        self.invertir_tramo(|_| 0, true);
    }

    pub fn marcar_hasta_fin(&mut self) {
        self.invertir_tramo(|_| usize::MAX, true);
    }

    pub fn marcar_arriba(&mut self) {
        self.invertir_tramo(|actual| actual.saturating_sub(1), false);
    }

    pub fn marcar_abajo(&mut self) {
        self.invertir_tramo(|actual| actual.saturating_add(1), false);
    }

    fn invertir_tramo(&mut self, destino: impl Fn(usize) -> usize, con_destino: bool) {
        if self.panel_activo != PanelActivo::Notas || self.notas.is_empty() {
            return;
        }

        let ultimo = self.notas.len() - 1;
        let actual = self.estado_notas.selected().unwrap_or(0).min(ultimo);
        let objetivo = destino(actual).min(ultimo);

        let tramo = if con_destino || objetivo == actual {
            actual.min(objetivo)..=actual.max(objetivo)
        } else {
            actual..=actual
        };

        let marcar = self.marcar_notas.get_or_insert_with(|| MarcarNotas {
            accion: None,
            marcadas: HashSet::new(),
        });

        for nota in &self.notas[tramo] {
            if !marcar.marcadas.remove(&nota.id_nota) {
                marcar.marcadas.insert(nota.id_nota);
            }
        }

        self.seleccionar_nota(objetivo);
        self.mostrar_nota_seleccionada();
    }

    //
    // Selector sin acción: Shift + t, Shift + d o
    // Shift + Del actúan sobre las marcadas como Enter en
    // el selector de esa acción. Sin marcadas no hace
    // nada. Duplicar no se permite en la papelera.
    //
    pub fn accion_marcadas(&mut self, accion: AccionMarcar) {
        let Some(marcar) = self.marcar_notas.as_ref() else {
            return;
        };

        if marcar.marcadas.is_empty() {
            return;
        }

        if accion == AccionMarcar::Duplicar && self.notas_en_papelera() {
            self.mensaje = Some(format!(
                "{} No se pueden duplicar notas en la papelera.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        self.ejecutar_marcadas(accion);
    }

    //
    // Barra espaciadora: marca o desmarca la nota
    // seleccionada y baja a la siguiente (en la última se
    // queda).
    //
    pub fn alternar_marca_nota(&mut self) {
        let Some(id_nota) = self
            .estado_notas
            .selected()
            .and_then(|indice| self.notas.get(indice))
            .map(|nota| nota.id_nota)
        else {
            return;
        };

        let Some(marcar) = self.marcar_notas.as_mut() else {
            return;
        };

        if !marcar.marcadas.remove(&id_nota) {
            marcar.marcadas.insert(id_nota);
        }

        self.mover_abajo();
    }

    //
    // Barra espaciadora en el panel Notas (fuera del
    // selector): entra en el selector sin acción, como
    // Shift + ↑ / ↓, y marca la nota seleccionada (baja a
    // la siguiente). Sin notas no hace nada.
    //
    pub fn entrar_multiseleccion(&mut self) {
        if self.panel_activo != PanelActivo::Notas || self.notas.is_empty() {
            return;
        }

        if self.estado_notas.selected().is_none() {
            self.estado_notas.select(Some(0));
        }

        self.marcar_notas = Some(MarcarNotas {
            accion: None,
            marcadas: HashSet::new(),
        });

        self.alternar_marca_nota();
        self.mostrar_nota_seleccionada();
    }

    // Esc: se quitan las marcas y vuelve la ▶.
    pub fn cancelar_marcar_notas(&mut self) {
        self.marcar_notas = None;
    }

    //
    // Enter: sin notas marcadas sale del selector sin
    // hacer nada. Con notas marcadas, al borrar pide
    // confirmación (ventana "Eliminar nota") y al trasladar
    // abre "Destino"; si se cancela, se vuelve al selector
    // con las marcas.
    //
    pub fn confirmar_marcar_notas(&mut self) {
        let Some(accion) = self.marcar_notas.as_ref().and_then(|m| m.accion) else {
            return;
        };

        self.ejecutar_marcadas(accion);
    }

    //
    // Borra, traslada o duplica las notas marcadas (con
    // confirmación o "Destino"). Si se cancela, se vuelve
    // al selector con las marcas, y con la acción que
    // tuviera (o sin ella).
    //
    fn ejecutar_marcadas(&mut self, accion: AccionMarcar) {
        let Some(marcar) = self.marcar_notas.as_ref() else {
            return;
        };

        //
        // En el orden de la lista, no en el de marcado.
        //
        let notas: Vec<&Nota> = self
            .notas
            .iter()
            .filter(|nota| marcar.marcadas.contains(&nota.id_nota))
            .collect();

        if notas.is_empty() {
            self.marcar_notas = None;
            return;
        }

        let varias: Vec<i64> = notas.iter().map(|nota| nota.id_nota).collect();

        let titulo = if varias.len() == 1 {
            notas[0].titulo.clone()
        } else {
            format!("{} Notas marcadas", varias.len())
        };

        match accion {
            AccionMarcar::Borrar => {
                self.eliminar_nota = Some(EliminarNota {
                    id_nota: varias[0],
                    titulo,
                    varias,
                    aceptar: false,
                    permanente: self.notas_en_papelera(),
                });
            }

            //
            // Estructura pasa a "Destino", como con Ctrl + t.
            //
            AccionMarcar::Trasladar => {
                let Some(destinos) = self.destinos_mover_notas(false) else {
                    self.mensaje = Some(format!(
                        "{} No hay ninguna rama a la que mover las notas.",
                        config::ICONO_ELIMINAR_RAMA
                    ));
                    self.mensaje_solo = true;
                    return;
                };

                self.mover_nota = Some(MoverNota {
                    id_nota: varias[0],
                    titulo,
                    varias,
                    duplicar: false,
                    destinos,
                });
            }

            //
            // "Destino" como al trasladar, pero la rama de
            // las notas también se puede elegir y es la que
            // sale seleccionada al abrir.
            //
            AccionMarcar::Duplicar => {
                let Some(destinos) = self.destinos_mover_notas(true) else {
                    return;
                };

                self.mover_nota = Some(MoverNota {
                    id_nota: varias[0],
                    titulo,
                    varias,
                    duplicar: true,
                    destinos,
                });
            }
        }
    }

    // ======================================================
    // Ctrl + d en Notas o en "Vista de la Nota": duplica la
    // nota en la misma rama, con el mismo título y texto
    // (fecha de creación la actual, sin fecha de
    // modificación). La copia queda seleccionada (justo
    // debajo de la original, por el orden de título e id),
    // se ve en "Vista de la Nota" y se abre "Editar
    // título"; el foco se queda en el panel donde estaba.
    // Si se cancela, la copia se queda con el título
    // original. No en la papelera.
    // ======================================================

    pub fn duplicar_nota(&mut self) {
        self.seleccionar_nota_vista();

        let Some(nota) = self.nota_objetivo() else {
            return;
        };

        let id_nota = nota.id_nota;
        let titulo = nota.titulo.clone();

        if self.notas_en_papelera() {
            self.mensaje = Some(format!(
                "{} No se pueden duplicar notas en la papelera.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        let Some(id_arbol) = self.rama_notas else {
            return;
        };

        let resultado = tree::cargar_texto_nota(id_nota)
            .and_then(|texto| {
                let titulo_copia = format!("{}{}", config::PREFIJO_COPIA, titulo);
                tree::insertar_nota(id_arbol, &titulo_copia, &texto)
            });

        match resultado {

            Ok(id_copia) => {
                //
                // Se recarga el árbol (cambia el número de
                // notas de la rama) sin mover su selección;
                // ya recarga las notas.
                //
                let id_seleccionada = self
                    .estado_arbol
                    .selected()
                    .and_then(|posicion| self.visibles.get(posicion))
                    .map(|&indice| self.nodos_arbol[indice].id_arbol);

                match id_seleccionada {
                    Some(id) => self.recargar_arbol(id),
                    None => self.cargar_notas(),
                }

                if let Some(posicion) = self.notas.iter().position(|n| n.id_nota == id_copia) {
                    self.seleccionar_nota(posicion);
                    self.mostrar_nota();
                }

                self.abrir_editar_titulo_seleccionada();

                if self.mensaje.is_none() {
                    self.mensaje = Some(format!(
                        "{} Nota '{}' duplicada.",
                        config::ICONO_OK,
                        titulo
                    ));
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al duplicar la nota: {}",
                    config::ICONO_ERROR,
                    e
                ));
                self.mensaje_solo = true;
            }
        }
    }

    // ======================================================
    // Ctrl + t en el panel Notas: empieza a mover la nota
    // seleccionada. Sin nota seleccionada no hace nada.
    // ======================================================

    pub fn abrir_mover_nota(&mut self) {
        self.seleccionar_nota_vista();

        let Some(nota) = self.nota_objetivo() else {
            return;
        };

        let id_nota = nota.id_nota;
        let titulo = nota.titulo.clone();

        let Some(destinos) = self.destinos_mover_notas(false) else {
            self.mensaje = Some(format!(
                "{} No hay ninguna rama a la que mover la nota '{}'.",
                config::ICONO_ELIMINAR_RAMA,
                titulo
            ));
            self.mensaje_solo = true;
            return;
        };

        self.mover_nota = Some(MoverNota {
            id_nota,
            titulo,
            varias: Vec::new(),
            duplicar: false,
            destinos,
        });
    }

    //
    // Ramas de destino para mover notas de la rama de
    // `rama_notas`: el árbol completo sin 'Eliminadas' ni
    // su contenido, con la rama de origen en gris. Con
    // `con_origen` (Shift + d, duplicar varias notas) la
    // rama de origen también es válida y sale
    // seleccionada. None si no hay ninguna rama válida.
    //
    fn destinos_mover_notas(&self, con_origen: bool) -> Option<TrasladarRama> {
        let id_origen = self.rama_notas?;

        let texto_origen = self
            .nodos_arbol
            .iter()
            .find(|nodo| nodo.id_arbol == id_origen)
            .map(|nodo| nodo.texto.clone())
            .unwrap_or_default();

        let mut lineas = Vec::new();
        let mut validas = Vec::new();

        for (indice, nodo) in self.nodos_arbol.iter().enumerate() {

            if nodo.en_eliminadas || nodo.es_eliminadas {
                continue;
            }

            lineas.push(indice);
            validas.push(con_origen || nodo.id_arbol != id_origen);
        }

        if !validas.iter().any(|&v| v) {
            return None;
        }

        let mut destinos = TrasladarRama {
            id_arbol: id_origen,
            texto: texto_origen,
            duplicar: false,
            lineas,
            validas,
            estado: ListState::default(),
            filas: 1,
        };

        //
        // 'root' es la primera línea (si las notas están
        // en 'root', la siguiente válida).
        //
        destinos.inicio();

        if con_origen {
            if let Some(posicion) = destinos
                .lineas
                .iter()
                .position(|&indice| self.nodos_arbol[indice].id_arbol == id_origen)
            {
                destinos.estado.select(Some(posicion));
            }
        }

        Some(destinos)
    }

    // ======================================================
    // Ins en el panel Notas: abre "Nueva nota" para la
    // rama cuyas notas se ven. No en la papelera.
    // ======================================================

    pub fn abrir_nueva_nota(&mut self) {
        if self.panel_activo != PanelActivo::Notas {
            return;
        }

        let Some(id_arbol) = self.rama_notas else {
            return;
        };

        let en_papelera = self
            .nodos_arbol
            .iter()
            .find(|nodo| nodo.id_arbol == id_arbol)
            .is_some_and(|nodo| nodo.es_eliminadas || nodo.en_eliminadas);

        if en_papelera {
            self.mensaje = Some(format!(
                "{} No se pueden añadir notas en la papelera.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        self.nueva_nota = Some(NuevaNota {
            id_arbol,
            id_nota: None,
            titulo_original: String::new(),
            texto_original: String::new(),
            titulo: CampoTexto::new("", NUEVA_NOTA_MAX_TITULO),
            texto: AreaTexto::new(),
            campo: CampoNota::Titulo,
            descartar: None,
        });
    }

    // ======================================================
    // Enter en "Vista de la Nota": edita la nota que se ve
    // en el mismo panel que "Nueva nota", con su título y
    // su texto. El cursor empieza en el texto de la nota
    // (desde el 18.11.2026; antes en el título), en la
    // misma línea y columna que tenía en la vista (punto
    // 27 a, 19.12.2026); el dibujo desplaza el texto para
    // que se vea. La selección de la vista no pasa.
    // ======================================================

    pub fn abrir_editar_nota(&mut self) {
        let Some(vista) = self.nota_vista.as_ref() else {
            return;
        };

        let Some(nota) = self.nota_en_vista() else {
            return;
        };

        let Some(id_arbol) = self.rama_notas else {
            return;
        };

        let titulo = nota.titulo.clone();
        let texto = vista.texto.clone();
        let id_nota = vista.id_nota;

        let mut area = AreaTexto::desde(&texto);

        if vista.area.linea < area.lineas.len() {
            area.linea = vista.area.linea;
            area.columna = vista.area.columna;
        }

        self.nueva_nota = Some(NuevaNota {
            id_arbol,
            id_nota: Some(id_nota),
            titulo_original: titulo.clone(),
            texto_original: texto.clone(),
            titulo: CampoTexto::new(&titulo, NUEVA_NOTA_MAX_TITULO.max(titulo.chars().count())),
            texto: area,
            campo: CampoNota::Texto,
            descartar: None,
        });
    }

    // ======================================================
    // Ctrl + r en el panel Notas: "Editar título" con el
    // título de la nota seleccionada y el cursor al final.
    // También en las notas de 'Eliminadas'.
    // ======================================================

    pub fn abrir_editar_titulo(&mut self) {
        if self.panel_activo != PanelActivo::Notas {
            return;
        }

        self.abrir_editar_titulo_seleccionada();
    }

    //
    // "Editar título" de la nota seleccionada en Notas,
    // esté donde esté el foco (también tras Ctrl + d desde
    // "Vista de la Nota").
    //
    fn abrir_editar_titulo_seleccionada(&mut self) {
        let Some(nota) = self
            .estado_notas
            .selected()
            .and_then(|posicion| self.notas.get(posicion))
        else {
            return;
        };

        let titulo = nota.titulo.clone();

        self.editar_titulo = Some(EditarTitulo {
            id_nota: nota.id_nota,
            titulo: CampoTexto::new(&titulo, NUEVA_NOTA_MAX_TITULO.max(titulo.chars().count())),
            titulo_original: titulo,
        });
    }

    pub fn cerrar_editar_titulo(&mut self) {
        self.editar_titulo = None;
    }

    //
    // Enter en el campo o en ACEPTAR de "Editar título":
    // sin título se avisa y el
    // panel sigue abierto; sin cambios solo se cierra. Al
    // guardar, la nota sigue seleccionada en Notas.
    //
    pub fn guardar_editar_titulo(&mut self) {
        let Some(dialogo) = self.editar_titulo.as_ref() else {
            return;
        };

        let titulo = dialogo.titulo.texto.trim().to_string();
        let id_nota = dialogo.id_nota;

        //
        // Sin título: aviso y la ventana sigue abierta.
        //
        if titulo.is_empty() {
            self.mensaje = Some(format!(
                "{} La nota necesita un título.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        if titulo == dialogo.titulo_original {
            self.editar_titulo = None;
            return;
        }

        match tree::renombrar_nota(id_nota, &titulo) {

            Ok(()) => {
                self.editar_titulo = None;

                let id_seleccionada = self
                    .estado_arbol
                    .selected()
                    .and_then(|posicion| self.visibles.get(posicion))
                    .map(|&indice| self.nodos_arbol[indice].id_arbol);

                match id_seleccionada {
                    Some(id) => self.recargar_arbol(id),
                    None => self.cargar_notas(),
                }

                if let Some(posicion) = self.notas.iter().position(|n| n.id_nota == id_nota) {
                    self.seleccionar_nota(posicion);
                }

                self.mensaje = Some(format!(
                    "{} Título cambiado a '{}'.",
                    config::ICONO_OK,
                    titulo
                ));
                self.mensaje_solo = true;
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al cambiar el título: {}",
                    config::ICONO_ERROR,
                    e
                ));
                self.mensaje_solo = true;
            }
        }
    }

    //
    // Esc: sin nada escrito se cierra; si no, se pregunta
    // "¿Descartar los cambios?" (empieza en NO).
    //
    pub fn cancelar_nueva_nota(&mut self) {
        let Some(nota) = self.nueva_nota.as_mut() else {
            return;
        };

        if nota.hay_cambios() {
            nota.descartar = Some(false);
        } else {
            self.nueva_nota = None;
        }
    }

    //
    // Enter en "¿Descartar los cambios?": SÍ cierra sin
    // guardar; NO vuelve a la nota.
    //
    pub fn confirmar_descartar(&mut self) {
        let Some(nota) = self.nueva_nota.as_mut() else {
            return;
        };

        if nota.descartar == Some(true) {
            self.nueva_nota = None;
        } else {
            nota.descartar = None;
        }
    }

    // Esc en "¿Descartar los cambios?": vuelve a la nota.
    pub fn volver_a_nota(&mut self) {
        if let Some(nota) = self.nueva_nota.as_mut() {
            nota.descartar = None;
        }
    }

    //
    // Ctrl + g: guarda la nota (nueva o editada). Sin
    // título no se guarda. Una nota editada sin cambios no
    // se vuelve a grabar (no cambia su fecha). Después se
    // cierra el panel y la nota queda seleccionada en el
    // panel Notas y en "Vista de la Nota".
    //
    pub fn guardar_nueva_nota(&mut self) {
        let Some(nota) = self.nueva_nota.as_ref() else {
            return;
        };

        let titulo = nota.titulo.texto.trim().to_string();

        //
        // Sin título: aviso y el cursor pasa al título.
        //
        if titulo.is_empty() {
            if let Some(nota) = self.nueva_nota.as_mut() {
                nota.campo = CampoNota::Titulo;
            }

            self.mensaje = Some(format!(
                "{} La nota necesita un título.",
                config::ICONO_ELIMINAR_RAMA
            ));
            self.mensaje_solo = true;
            return;
        }

        let id_arbol = nota.id_arbol;
        let texto = nota.texto.texto();

        let resultado = match nota.id_nota {
            None => tree::insertar_nota(id_arbol, &titulo, &texto),

            Some(id_nota) if !nota.hay_cambios() => Ok(id_nota),

            Some(id_nota) => {
                tree::modificar_nota(id_nota, &titulo, &texto).map(|()| id_nota)
            }
        };

        match resultado {

            Ok(id_nota) => {
                self.nueva_nota = None;

                //
                // Se recarga el árbol (cambia el número de
                // notas de la rama y la fecha de la última
                // actualización) sin mover su selección; ya
                // recarga las notas.
                //
                let id_seleccionada = self
                    .estado_arbol
                    .selected()
                    .and_then(|posicion| self.visibles.get(posicion))
                    .map(|&indice| self.nodos_arbol[indice].id_arbol);

                match id_seleccionada {
                    Some(id) => self.recargar_arbol(id),
                    None => self.cargar_notas(),
                }

                //
                // La nota nueva queda seleccionada y se ve en
                // "Vista de la Nota".
                //
                if let Some(posicion) = self.notas.iter().position(|n| n.id_nota == id_nota) {
                    self.seleccionar_nota(posicion);
                    self.mostrar_nota();
                }

                self.mensaje = Some(format!(
                    "{} Nota '{}' guardada.",
                    config::ICONO_OK,
                    titulo
                ));
                self.mensaje_solo = true;
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al guardar la nota: {}",
                    config::ICONO_ERROR,
                    e
                ));
                self.mensaje_solo = true;
            }
        }
    }

    // ======================================================
    // Copiar, cortar y pegar en el texto de la nota
    // (Ctrl + c, Ctrl + x y Ctrl + v) con el portapapeles
    // del sistema. En el título no hacen nada.
    // ======================================================

    fn portapapeles(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        if self.portapapeles.is_none() {
            self.portapapeles = Some(arboard::Clipboard::new()?);
        }

        Ok(self.portapapeles.as_mut().expect("portapapeles abierto"))
    }

    fn error_portapapeles(&mut self, e: arboard::Error) {
        self.mensaje = Some(format!(
            "{} Error con el portapapeles: {}",
            config::ICONO_ERROR,
            e
        ));
        self.mensaje_solo = true;
    }

    fn texto_nota_activo(&self) -> bool {
        self.nueva_nota
            .as_ref()
            .is_some_and(|nota| nota.campo == CampoNota::Texto)
    }

    //
    // Campo de una línea con el foco en la ventana abierta
    // (título de "Nueva nota" / "Editar nota", "Editar
    // título", icono y nombre de la rama, nombre y
    // descripción de la .db). El bool es true en el icono
    // de la rama, que solo admite "U", "+" y dígitos
    // hexadecimales. None con el foco en un botón o sin
    // ventana.
    //
    fn campo_activo(&mut self) -> Option<(&mut CampoTexto, bool)> {
        if let Some(buscar) = self.buscar.as_mut() {
            return Some((&mut buscar.texto, false));
        }

        if let Some(nota) = self.nueva_nota.as_mut() {
            return (nota.campo == CampoNota::Titulo).then_some((&mut nota.titulo, false));
        }

        if let Some(dialogo) = self.editar_titulo.as_mut() {
            return Some((&mut dialogo.titulo, false));
        }

        if let Some(dialogo) = self.formulario_rama.as_mut() {
            return match dialogo.campo {
                CampoRama::Icono => Some((&mut dialogo.icono, true)),
                CampoRama::Nombre => Some((&mut dialogo.nombre, false)),
            };
        }

        if let Some(dialogo) = self.formulario_bd.as_mut() {
            return match dialogo.campo {
                CampoBd::Nombre => Some((&mut dialogo.nombre, false)),
                CampoBd::Descripcion => Some((&mut dialogo.descripcion, false)),
            };
        }

        if let Some(dialogo) = self.exportar_rama.as_mut() {
            return Some((&mut dialogo.nombre, false));
        }

        if let Some(ajustes) = self.ajustes.as_mut() {
            if let Some(dialogo) = ajustes.exportar.as_mut() {
                return Some((&mut dialogo.nombre, false));
            }

            if ajustes.selector_color.is_some() {
                return None;
            }

            let activo = ajustes.activo;
            return ajustes.campos.get_mut(activo).map(|campo| (&mut campo.campo, false));
        }

        None
    }

    //
    // Ctrl + z: deshace el último cambio en el campo con
    // el foco o, en "Nueva nota" / "Editar nota", en el
    // texto si el foco está en él.
    //
    pub fn deshacer(&mut self) {
        if let Some(nota) = self.nueva_nota.as_mut() {
            if nota.campo == CampoNota::Texto {
                nota.texto.deshacer();
                return;
            }
        }

        if let Some((campo, _)) = self.campo_activo() {
            campo.deshacer();
        }
    }

    //
    // Ctrl + c / Ctrl + x en un campo de una línea: copia
    // la selección y, si `cortar`, la borra (solo si se ha
    // podido copiar). Sin selección no hace nada.
    //
    pub fn copiar_campo(&mut self, cortar: bool) {
        let Some(texto) = self
            .campo_activo()
            .and_then(|(campo, _)| campo.texto_seleccionado())
        else {
            return;
        };

        let resultado = self
            .portapapeles()
            .and_then(|portapapeles| portapapeles.set_text(texto));

        match resultado {
            Ok(()) => {
                if cortar {
                    if let Some((campo, _)) = self.campo_activo() {
                        campo.cortar();
                    }
                }
            }

            Err(e) => self.error_portapapeles(e),
        }
    }

    //
    // Ctrl + v en un campo de una línea: pega el texto del
    // portapapeles en una sola línea (ver CampoTexto::
    // pegar). En el icono de la rama solo entran sus
    // caracteres, en mayúsculas.
    //
    pub fn pegar_campo(&mut self) {
        if self.campo_activo().is_none() {
            return;
        }

        //
        // En los números de Ajustes solo entran dígitos.
        //
        let solo_digitos = self
            .ajustes
            .as_ref()
            .is_some_and(|ajustes| ajustes.campo_solo_digitos());

        let resultado = self
            .portapapeles()
            .and_then(|portapapeles| portapapeles.get_text());

        match resultado {
            Ok(texto) => {
                if let Some((campo, es_icono)) = self.campo_activo() {
                    campo.pegar(&texto, |c| {
                        if solo_digitos {
                            c.is_ascii_digit().then_some(c)
                        } else if !es_icono {
                            Some(c)
                        } else if c.is_ascii_hexdigit() || matches!(c, 'u' | 'U' | '+') {
                            Some(c.to_ascii_uppercase())
                        } else {
                            None
                        }
                    });
                }
            }

            Err(arboard::Error::ContentNotAvailable) => {}

            Err(e) => self.error_portapapeles(e),
        }
    }

    //
    // Copia la selección. Si `cortar`, además la borra
    // (solo si se ha podido copiar).
    //
    pub fn copiar_nota(&mut self, cortar: bool) {
        if !self.texto_nota_activo() {
            self.copiar_campo(cortar);
            return;
        }

        let Some(texto) = self
            .nueva_nota
            .as_ref()
            .and_then(|nota| nota.texto.texto_seleccionado())
        else {
            return;
        };

        let resultado = self
            .portapapeles()
            .and_then(|portapapeles| portapapeles.set_text(texto));

        match resultado {
            Ok(()) => {
                if cortar {
                    if let Some(nota) = self.nueva_nota.as_mut() {
                        nota.texto.cortar();
                    }
                }
            }

            Err(e) => self.error_portapapeles(e),
        }
    }

    pub fn pegar_nota(&mut self) {
        if !self.texto_nota_activo() {
            self.pegar_campo();
            return;
        }

        let resultado = self
            .portapapeles()
            .and_then(|portapapeles| portapapeles.get_text());

        match resultado {
            Ok(texto) => {
                if let Some(nota) = self.nueva_nota.as_mut() {
                    nota.texto.insertar_texto(&texto);
                }
            }

            //
            // Portapapeles vacío o sin texto: no se pega nada.
            //
            Err(arboard::Error::ContentNotAvailable) => {}

            Err(e) => self.error_portapapeles(e),
        }
    }

    // Esc: se cancela y todo queda como estaba.
    pub fn cerrar_mover_nota(&mut self) {
        self.mover_nota = None;
    }

    //
    // Enter en "Destino" con Shift + d: duplica las notas
    // marcadas (en el orden de la lista) en la rama
    // elegida, en una transacción, y se sale del selector.
    // Si el destino es la propia rama, queda seleccionada
    // la primera copia; si no, la nota que ya lo estaba.
    // Se ve en "Vista de la Nota".
    //
    fn duplicar_notas(&mut self, ids: Vec<i64>, indice_destino: usize) {
        let id_destino = self.nodos_arbol[indice_destino].id_arbol;
        let texto_destino = self.nodos_arbol[indice_destino].texto.clone();

        self.mover_nota = None;
        self.marcar_notas = None;

        match tree::duplicar_notas(&ids, id_destino) {

            Ok(copias) => {
                let id_nota_antes = self
                    .estado_notas
                    .selected()
                    .and_then(|indice| self.notas.get(indice))
                    .map(|nota| nota.id_nota);

                let id_seleccionada = self
                    .estado_arbol
                    .selected()
                    .and_then(|posicion| self.visibles.get(posicion))
                    .map(|&indice| self.nodos_arbol[indice].id_arbol);

                //
                // Se recarga el árbol (cambia el número de
                // notas de las ramas) sin mover su
                // selección; ya recarga las notas.
                //
                match id_seleccionada {
                    Some(id) => self.recargar_arbol(id),
                    None => self.cargar_notas(),
                }

                let id_elegida = if self.rama_notas == Some(id_destino) {
                    copias.first().copied()
                } else {
                    id_nota_antes
                };

                let posicion = id_elegida
                    .and_then(|id| self.notas.iter().position(|n| n.id_nota == id))
                    .unwrap_or(0);

                self.seleccionar_nota(posicion);
                self.mostrar_nota();

                if self.mensaje.is_none() {
                    self.mensaje = Some(if ids.len() > 1 {
                        format!(
                            "{} {} notas duplicadas en '{}'.",
                            config::ICONO_OK,
                            ids.len(),
                            texto_destino
                        )
                    } else {
                        format!(
                            "{} La nota ha sido duplicada en '{}'.",
                            config::ICONO_OK,
                            texto_destino
                        )
                    });
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al duplicar las notas: {}",
                    config::ICONO_ERROR,
                    e
                ));
                self.mensaje_solo = true;
            }
        }
    }

    //
    // Enter: mueve la nota a la rama elegida. Después se
    // vuelve a leer y dibujar todo como estaba (ramas
    // contraídas, rama seleccionada, foco en Notas con las
    // notas de la misma rama). Queda seleccionada la primera
    // nota y se ve en "Vista de la Nota"; si no quedan
    // notas, la vista se vacía.
    //
    pub fn confirmar_mover_nota(&mut self) {
        let Some(mover) = self.mover_nota.as_ref() else {
            return;
        };

        let Some(indice_destino) = mover.destinos.destino() else {
            return;
        };

        if mover.duplicar {
            let ids = mover.varias.clone();
            self.duplicar_notas(ids, indice_destino);
            return;
        }

        let ids = if mover.varias.is_empty() {
            vec![mover.id_nota]
        } else {
            mover.varias.clone()
        };

        let id_destino = self.nodos_arbol[indice_destino].id_arbol;
        let texto_destino = self.nodos_arbol[indice_destino].texto.clone();

        //
        // Aceptado, también se sale del selector.
        //
        self.mover_nota = None;
        self.marcar_notas = None;

        match tree::mover_notas(&ids, id_destino) {

            Ok(()) => {
                if self
                    .nota_vista
                    .as_ref()
                    .is_some_and(|nota| ids.contains(&nota.id_nota))
                {
                    self.nota_vista = None;
                }

                let id_seleccionada = self
                    .estado_arbol
                    .selected()
                    .and_then(|posicion| self.visibles.get(posicion))
                    .map(|&indice| self.nodos_arbol[indice].id_arbol);

                self.estado_notas.select(Some(0));

                if let Some(id) = id_seleccionada {
                    self.recargar_arbol(id);
                }

                //
                // La primera nota que queda se ve en "Vista
                // de la Nota" (como si se pulsara Enter).
                //
                self.seleccionar_nota(0);
                self.mostrar_nota();

                //
                // Sin notas que mostrar, el foco pasa a
                // Estructura.
                //
                if self.notas.is_empty() {
                    self.panel_activo = PanelActivo::Estructura;
                }

                //
                // El aviso, una vez todo está restaurado.
                //
                if self.mensaje.is_none() {
                    self.mensaje = Some(if ids.len() > 1 {
                        format!(
                            "{} {} notas movidas a '{}'.",
                            config::ICONO_OK,
                            ids.len(),
                            texto_destino
                        )
                    } else {
                        format!(
                            "{} La nota ha sido movida a '{}'.",
                            config::ICONO_OK,
                            texto_destino
                        )
                    });
                    self.mensaje_solo = true;
                }
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al mover las notas: {}",
                    config::ICONO_ERROR,
                    e
                ));
            }
        }
    }

    //
    // Posición en `nodos_arbol` del padre de la rama en
    // `indice`: la anterior (en preorden) con un nivel
    // menos.
    //
    fn padre(&self, indice: usize) -> Option<usize> {
        let nivel = self.nodos_arbol.get(indice)?.nivel;

        if nivel == 0 {
            return None;
        }

        (0..indice)
            .rev()
            .find(|&i| self.nodos_arbol[i].nivel < nivel)
    }

    //
    // Vuelve a leer el árbol de la base de datos y deja
    // seleccionada la rama `id_seleccionar`.
    //
    fn recargar_arbol(&mut self, id_seleccionar: i64) {
        //
        // Tras cualquier cambio puede haber cambiado
        // ULTIMA_ACTUALIZACION_DB.
        //
        let resultado = tree::cargar_arbol();

        self.actualizar_titulo_bd();

        match resultado {

            Ok((nodos, reasignadas)) => {
                self.nodos_arbol = nodos;
                self.mensaje = None;
                self.avisar_huerfanas(&reasignadas);
            }

            Err(e) => {
                self.mensaje = Some(format!(
                    "{} Error al cargar el árbol: {}",
                    config::ICONO_ERROR,
                    e
                ));
                return;
            }
        }

        self.calcular_visibles();

        self.cargar_notas();

        let posicion = self.visibles.iter().position(|&indice| {
            self.nodos_arbol[indice].id_arbol == id_seleccionar
        });

        if let Some(posicion) = posicion {
            self.estado_arbol.select(Some(posicion));
        }
    }

    fn nodo_seleccionado(&self) -> Option<&NodoArbol> {
        if self.panel_activo != PanelActivo::Estructura {
            return None;
        }

        let posicion = self.estado_arbol.selected()?;
        let indice = *self.visibles.get(posicion)?;

        self.nodos_arbol.get(indice)
    }

    fn rama_seleccionada(&self) -> Option<i64> {
        self.nodo_seleccionado().map(|nodo| nodo.id_arbol)
    }

    //
    // Recorre el árbol (en preorden) ocultando los
    // descendientes de cada rama contraída. La rama
    // seleccionada no cambia de posición: las anteriores
    // a ella no se ven afectadas.
    //
    fn calcular_visibles(&mut self) {
        self.visibles.clear();

        let mut nivel_oculto: Option<usize> = None;

        for (indice, nodo) in self.nodos_arbol.iter().enumerate() {

            if let Some(nivel) = nivel_oculto {
                if nodo.nivel > nivel {
                    continue;
                }
                nivel_oculto = None;
            }

            self.visibles.push(indice);

            if self.contraidas.contains(&nodo.id_arbol) {
                nivel_oculto = Some(nodo.nivel);
            }
        }

        if let Some(posicion) = self.estado_arbol.selected() {
            self.seleccionar_rama(posicion);
        }
    }
}

//
// "1 rama", "3 ramas"...
//
fn contar(cuantas: usize, singular: &str, plural: &str) -> String {
    format!("{} {}", cuantas, if cuantas == 1 { singular } else { plural })
}
