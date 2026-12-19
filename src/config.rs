// ======================================================
// Configuración general SAN
// ======================================================

// Versión del programa (la pone el usuario; se ve en la
// pantalla de ayuda). La misma que la de Cargo.toml
// (26.12.0, Cargo pide tres números). Al crear una base
// de datos se guarda en su BD_VERSION (la versión con la
// que se creó), y va también en los ajustes exportados
// (.sanConfig.json).
pub const VERSION_SAN: &str = "26.12";

// Extensión de las bases de datos de SAN.
pub const BD_EXTENSION: &str = "db";

//
// Líneas que desplaza cada paso de la rueda del ratón en
// los textos (Vista de la Nota, editor de la nota y
// Ajustes). En las listas, cada paso mueve la selección
// una línea, como ↑ / ↓.
//
pub const LINEAS_RUEDA: usize = 3;

// Final del nombre de los ficheros de ajustes exportados
// (Ajustes / Preferencias, botones Exportar e Importar).
pub const AJUSTES_EXTENSION: &str = ".sanConfig.json";

// Extensión de las ramas exportadas (Ctrl + e en
// Estructura): "nombre.san.json", en la carpeta de san.
pub const RAMA_EXTENSION: &str = ".san.json";

// Valor de "programa" en los ficheros de ajustes: si no
// es este, el fichero no es de san y no se importa.
pub const AJUSTES_PROGRAMA: &str = "san";

// ======================================================
// Iconos de mensajes
// ======================================================

pub const ICONO_ERROR: &str = "❌";
pub const ICONO_OK: &str = "✅";

//
// Delante del nombre de una rama duplicada (Ctrl + d) y
// del título de una nota duplicada (Ctrl + d, Shift + d).
//
pub const PREFIJO_COPIA: &str = "(Copia) ";
pub const ICONO_INFO: &str = "ℹ";
pub const ICONO_WARNING: &str = "\u{26A0}\u{FE0F}"; // ⚠️

// ======================================================
// Iconos del árbol
// ======================================================

// Delante de una rama contraída que tiene ramas por debajo.
pub const ICONO_RAMA_CONTRAIDA: &str = "\u{25B6}"; // ▶

// Al final de la línea (junto al borde derecho del panel)
// de la rama cuyas notas se ven en el panel Notas.
pub const ICONO_RAMA_NOTAS: &str = "\u{25C0}"; // ◀

// En la primera columna del panel Notas, delante de la
// nota que se ve en "Vista de la Nota".
pub const ICONO_NOTA_VISTA: &str = "\u{25B6}"; // ▶

// Marca de las notas elegidas al marcar varias notas
// (Shift + Del en el panel Notas).
pub const ICONO_NOTA_MARCADA: &str = "\u{2705}"; // ✅

// Icono de la pregunta de la ventana "Eliminar rama".
pub const ICONO_ELIMINAR_RAMA: &str = "\u{1F6A8}"; // 🚨

// Icono por defecto de una rama nueva (📂).
pub const ICONO_RAMA_NUEVA: &str = "U+1F4C2";

// ======================================================
// Colores ANSI
// ======================================================

pub const ANSI_RESET: &str = "\x1b[0m";

pub const ANSI_RED_BOLD: &str = "\x1b[1;31m";
pub const ANSI_GREEN_BOLD: &str = "\x1b[1;32m";

// ======================================================
// Tamaño mínimo terminal
// ======================================================

pub const MIN_SCREEN_WIDTH: u16 = 100;
pub const MIN_SCREEN_HEIGHT: u16 = 25;

// Desde este ancho de pantalla el panel Estructura
// muestra barra de scroll (si hay más ramas que filas).
pub const ANCHO_BARRA_SCROLL: u16 = 125;

// ======================================================
// Layout
// ======================================================

// Porcentaje del ancho para el panel Estructura (la
// columna derecha se queda con el resto) y del alto de
// esa columna para el panel Notas (Vista de la Nota, el
// resto). Los valores de verdad se leen de
// TB_PREFERENCIAS al abrir cada base de datos; estos se
// usan sin ninguna abierta o si el valor guardado no es
// válido.
pub const PANEL_ESTRUCTURA_ANCHO: u16 = 35;
pub const PANEL_NOTAS_ALTO: u16 = 35;

// Rangos permitidos (en %). Los complementarios van de
// 100 - MAX a 100 - MIN.
pub const PANEL_ESTRUCTURA_ANCHO_MIN: u16 = 30;
pub const PANEL_ESTRUCTURA_ANCHO_MAX: u16 = 50;
pub const PANEL_NOTAS_ALTO_MIN: u16 = 30;
pub const PANEL_NOTAS_ALTO_MAX: u16 = 50;

// Tamaño (columnas y filas del terminal) de los paneles
// en modo editar Nota. Los valores de verdad se leen de
// TB_PREFERENCIAS (ANCHO_EDICION_NOTAS y
// ALTO_EDICION_NOTAS); estos se usan sin base de datos
// abierta o si el valor guardado no es válido.
pub const ANCHO_EDICION_NOTAS: u16 = 84;
pub const ALTO_EDICION_NOTAS: u16 = 20;

// Valores mínimos (caben de sobra en la pantalla mínima,
// MIN_SCREEN_WIDTH x MIN_SCREEN_HEIGHT).
pub const ANCHO_EDICION_NOTAS_MIN: u16 = 80;
pub const ALTO_EDICION_NOTAS_MIN: u16 = 20;

// Tamaño fijo (columnas y filas del terminal) de la
// pantalla de ayuda (Ctrl + a). Con la pantalla mínima
// (MIN_SCREEN_WIDTH x MIN_SCREEN_HEIGHT) deja visibles
// la línea superior y la inferior.
pub const AYUDA_ANCHO: u16 = 100;
pub const AYUDA_ALTO: u16 = 23;

pub const LINEA_SUPERIOR_ALTO: u16 = 1;
pub const LINEA_INFERIOR_ALTO: u16 = 1;

// ======================================================
// Rutas
// ======================================================

//
// Carpeta de SAN dentro de la del usuario: en Linux
// $HOME/san/ (/home/<usuario>/san/) y en Windows
// %USERPROFILE%\san\ (C:\Users\<usuario>\san\), siempre
// acabada en barra.
//
#[cfg(windows)]
const VARIABLE_USUARIO: &str = "USERPROFILE";

#[cfg(not(windows))]
const VARIABLE_USUARIO: &str = "HOME";

const CARPETA_SAN: &str = "san";

//
// Carpeta elegida al arrancar con el parámetro "." (la
// carpeta en curso de la terminal), con "--rutadb=<ruta>"
// o con "--ficherodb=<ruta>" (la carpeta del fichero),
// siempre acabada en barra. Si se ha fijado, la
// usa todo SAN en lugar de la de siempre: lista de .db,
// crear .db nuevas y exportar o importar ajustes.
//
static RUTA_SAN: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

//
// Fichero elegido al arrancar con "--ficherodb=<ruta>": se
// abre al iniciar san, sin pasar por el selector.
//
static FICHERO_INICIAL: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

pub fn fijar_fichero_inicial(ruta: std::path::PathBuf) {
    let _ = FICHERO_INICIAL.set(ruta);
}

pub fn obtener_fichero_inicial() -> Option<std::path::PathBuf> {
    FICHERO_INICIAL.get().cloned()
}

pub fn fijar_ruta_san(ruta: std::path::PathBuf) {
    let _ = RUTA_SAN.set(con_barra_final(ruta));
}

//
// Devuelve la ruta acabada en barra ("/", o "\" o "/" en
// Windows); si no la tiene, le añade la del sistema. Así la
// ruta queda completa y se le puede unir luego el fichero.
//
fn con_barra_final(ruta: std::path::PathBuf) -> std::path::PathBuf {
    let mut texto = ruta.into_os_string();
    let acaba_en_barra = texto
        .to_str()
        .map(|t| t.ends_with('/') || t.ends_with(std::path::MAIN_SEPARATOR))
        .unwrap_or(false);

    if !acaba_en_barra {
        texto.push(std::path::MAIN_SEPARATOR_STR);
    }

    std::path::PathBuf::from(texto)
}

pub fn obtener_ruta_san() -> std::path::PathBuf {
    if let Some(ruta) = RUTA_SAN.get() {
        return ruta.clone();
    }

    let usuario = std::env::var_os(VARIABLE_USUARIO)
        .unwrap_or_else(|| panic!("No se pudo obtener {}", VARIABLE_USUARIO));

    con_barra_final(std::path::Path::new(&usuario).join(CARPETA_SAN))
}
