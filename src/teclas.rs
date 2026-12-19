// ======================================================
// ATAJOS DE TECLADO DE SAN
// ======================================================
//
// Aquí están, todos juntos, los atajos propios de san.
// Si quieres cambiar uno, cambia aquí su letra (o su
// número de tecla F) y vuelve a compilar: el atajo y los
// textos que lo nombran (la ayuda con Ctrl + a y la línea
// inferior) cambian a la vez.
//
//   Tecla::Ctrl('e')    Ctrl + e
//   Tecla::Shift('t')   Shift + t (la letra, en minúscula)
//   Tecla::F(8)         F8
//
// No están aquí, y no se cambian desde este fichero:
//
//   - Las teclas de edición (Ctrl + c, Ctrl + x, Ctrl + v
//     y Ctrl + z).
//   - Las de moverse por los paneles y las listas
//     (Tabulador, teclas de cursor, Inicio, Fin, RePág,
//     AvPág, Enter, Esc, barra espaciadora, + y -).
//   - Ins (nueva rama o nota), Del (eliminar) y Shift + Del
//     (marcar varias notas para borrar).
//
// Ten en cuenta al elegir:
//
//   - Algunas combinaciones el terminal las confunde con
//     otras teclas y no llegan a san como atajo:
//       Ctrl + i  llega como el Tabulador.
//       Ctrl + m  llega como Enter.
//       Ctrl + h  llega como Borrar (Backspace) en
//                 algunos terminales.
//       Ctrl + c, Ctrl + x, Ctrl + v y Ctrl + z ya son de
//                 edición.
//     Y algunos terminales se quedan para sí otras (por
//     ejemplo Ctrl + s o Ctrl + w): pruébalas antes.
//   - No repitas la misma combinación en dos atajos que
//     funcionen a la vez en el mismo sitio. Los atajos
//     generales funcionan en los tres paneles; los "de
//     Estructura" y "de Notas", solo en ese panel.
//   - Shift + letra solo vale con letras; no uses Shift
//     con una letra que ya se use para escribir en ese
//     sitio (en los paneles no se escribe, así que vale).
// ======================================================

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy)]
pub enum Tecla {
    Ctrl(char),
    Shift(char),
    F(u8),
}

impl Tecla {

    //
    // true si `key` es esta combinación. Ctrl + Alt no
    // cuenta como Ctrl: en Windows AltGr llega así y es
    // para escribir (@, #, €, [, ]...).
    //
    pub fn pulsada(&self, key: &KeyEvent) -> bool {
        let control = key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);

        match (*self, key.code) {
            (Tecla::Ctrl(letra), KeyCode::Char(c)) => {
                control && c == letra
            }
            (Tecla::Shift(letra), KeyCode::Char(c)) => {
                !control && c == letra.to_ascii_uppercase()
            }
            (Tecla::F(numero), KeyCode::F(n)) => numero == n,
            _ => false,
        }
    }

    //
    // Texto de la combinación para la ayuda y la línea
    // inferior: "Ctrl + e", "Shift + t", "F8".
    //
    pub fn texto(&self) -> String {
        match *self {
            Tecla::Ctrl(letra) => format!("Ctrl + {}", letra.to_ascii_lowercase()),
            Tecla::Shift(letra) => format!("Shift + {}", letra.to_ascii_lowercase()),
            Tecla::F(numero) => format!("F{}", numero),
        }
    }
}

// ------------------------------------------------------
// Generales (en los tres paneles)
// ------------------------------------------------------

// Muestra la ayuda del panel activo.
pub const AYUDA: Tecla = Tecla::Ctrl('a');

// Crea una base de datos (.db) nueva.
pub const NUEVA_BD: Tecla = Tecla::Ctrl('n');

// Abre otra base de datos (.db).
pub const OTRA_BD: Tecla = Tecla::Ctrl('o');

// Abre los ajustes (colores y tamaños).
pub const AJUSTES: Tecla = Tecla::Ctrl('p');

// Sale de san.
pub const SALIR: Tecla = Tecla::Ctrl('q');

// Busca notas por su título. También, en los resultados,
// hace una búsqueda nueva.
pub const BUSCAR: Tecla = Tecla::F(8);

// ------------------------------------------------------
// Estructura y Notas
// ------------------------------------------------------

// En Estructura edita la rama; en Notas, el título de la
// nota.
pub const EDITAR: Tecla = Tecla::Ctrl('r');

// En Estructura traslada la rama; en Notas mueve la nota
// a otra rama.
pub const TRASLADAR: Tecla = Tecla::Ctrl('t');

// En Estructura duplica la rama; en Notas, la nota.
pub const DUPLICAR: Tecla = Tecla::Ctrl('d');

// ------------------------------------------------------
// Solo en Estructura
// ------------------------------------------------------

// Exporta la rama seleccionada a un fichero .san.json.
pub const EXPORTAR_RAMA: Tecla = Tecla::Ctrl('e');

// Importa un fichero .san.json en la rama seleccionada.
pub const IMPORTAR_RAMA: Tecla = Tecla::Ctrl('l');

// ------------------------------------------------------
// Solo en Notas (también dentro de la selección múltiple)
// ------------------------------------------------------

// Marca varias notas para trasladarlas.
pub const TRASLADAR_VARIAS: Tecla = Tecla::Shift('t');

// Marca varias notas para duplicarlas.
pub const DUPLICAR_VARIAS: Tecla = Tecla::Shift('d');

// ------------------------------------------------------
// En ventanas concretas
// ------------------------------------------------------

// "Nueva nota" y "Editar nota": guarda la nota.
pub const GUARDAR_NOTA: Tecla = Tecla::Ctrl('g');

// "Ajustes": aplica y guarda los cambios.
pub const APLICAR_AJUSTES: Tecla = Tecla::Ctrl('a');
