use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use std::str::FromStr;

use ratatui::style::{Color, Style};
use rusqlite::{Connection, OpenFlags};

use crate::config;
use crate::tree;

// ======================================================
// Versión del esquema. Se guarda en `PRAGMA user_version`.
// Al cambiar el esquema: subir este número y añadir el
// paso de migración correspondiente en `migrar`.
// (Distinta de BD_VERSION, que define el usuario.)
// ======================================================

const VERSION_ESQUEMA: i64 = 1;

// Tablas que debe tener una base de datos de SAN.
const TABLAS_SAN: [&str; 3] = [
    "TB_ARBOL",
    "TB_NOTAS",
    "TB_PREFERENCIAS",
];

// Campos añadidos después de crear las primeras bases de
// datos: si faltan, la base de datos no es válida.
const CAMPOS_SAN: [(&str, &str); 3] = [
    ("TB_ARBOL", "ESTADO_RAMA"),
    ("TB_PREFERENCIAS", "DESCRIPCION"),
    ("TB_PREFERENCIAS", "TIPO"),
];

// Parámetros de TB_PREFERENCIAS propios de cada base de
// datos (no tienen valor por defecto).
pub const PARAM_BD_VERSION: &str = "BD_VERSION";
pub const PARAM_BD_DESCRIPCION: &str = "BD_DESCRIPCION";

// Fecha y hora ("dd.mm.yyyy hh:mm", hora local) del
// último cambio en los datos: añadir, renombrar,
// trasladar o eliminar (a 'Eliminadas' o de forma
// permanente). Al crear la base de datos, la de su
// creación. Contraer y expandir ramas no cuentan.
pub const PARAM_ULTIMA_ACTUALIZACION: &str = "ULTIMA_ACTUALIZACION_DB";

// Fecha y hora ("dd.mm.yyyy hh:mm", hora local) de
// creación de la base de datos. Se guarda al crearla y no
// cambia; en las creadas antes del 14.11.2026 está vacía
// (no se sabe).
pub const PARAM_FECHA_CREACION: &str = "FECHA_CREACION_DB";

// Valores de TB_PREFERENCIAS.TIPO: los internos los pone
// la aplicación (o el programador) y no se podrán editar
// en Ajustes (Ctrl + p); los editables, sí.
pub const TIPO_INTERNO: i64 = 0;
pub const TIPO_EDITABLE: i64 = 1;

// ======================================================
// Todos los parámetros de TB_PREFERENCIAS, con su
// descripción y su tipo. `valor` es el valor inicial;
// None en los propios de cada base de datos, que se
// guardan al crearla. Una base de datos de SAN debe
// tenerlos todos.
// ======================================================

struct Parametro {
    nombre: &'static str,
    valor: Option<&'static str>,
    tipo: i64,
    descripcion: &'static str,
}

const PARAMETROS: [Parametro; 22] = [
    Parametro {
        nombre: PARAM_BD_DESCRIPCION,
        valor: None,
        tipo: TIPO_EDITABLE,
        descripcion: "Breve descripción del contenido de la BB.DD.",
    },
    Parametro {
        nombre: PARAM_BD_VERSION,
        valor: None,
        tipo: TIPO_INTERNO,
        descripcion: "Versión del programa con la que se creó la BB.DD.",
    },
    Parametro {
        nombre: PARAM_ULTIMA_ACTUALIZACION,
        valor: None,
        tipo: TIPO_INTERNO,
        descripcion: "Última actualización de la BB.DD.",
    },
    Parametro {
        nombre: PARAM_FECHA_CREACION,
        valor: None,
        tipo: TIPO_INTERNO,
        descripcion: "Fecha de creación de la BB.DD.",
    },

    Parametro {
        nombre: "PANEL_ESTRUCTURA_COLOR_FONDO",
        valor: Some("Black"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color de fondo del panel \"Estructura\".",
    },
    Parametro {
        nombre: "PANEL_ESTRUCTURA_COLOR_TEXTO",
        valor: Some("White"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color del texto del panel \"Estructura\".",
    },

    Parametro {
        nombre: "PANEL_NOTAS_COLOR_FONDO",
        valor: Some("Black"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color de fondo del panel \"Notas\".",
    },
    Parametro {
        nombre: "PANEL_NOTAS_COLOR_TEXTO",
        valor: Some("White"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color del texto del panel \"Notas\".",
    },

    Parametro {
        nombre: "PANEL_VISTA_NOTA_COLOR_FONDO",
        valor: Some("Black"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color de fondo del panel \"Vista de la Nota\".",
    },
    Parametro {
        nombre: "PANEL_VISTA_NOTA_COLOR_TEXTO",
        valor: Some("White"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color del texto del panel \"Vista de la Nota\".",
    },

    Parametro {
        nombre: "PANEL_EDICION_NOTA_COLOR_FONDO",
        valor: Some("Black"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color de fondo del panel de edición de notas.",
    },
    Parametro {
        nombre: "PANEL_EDICION_NOTA_COLOR_TEXTO",
        valor: Some("White"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color del texto del panel de edición de notas.",
    },

    Parametro {
        nombre: "PANEL_INFORMATIVO_COLOR_FONDO",
        valor: Some("Black"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color de fondo del resto de paneles.",
    },
    Parametro {
        nombre: "PANEL_INFORMATIVO_COLOR_TEXTO",
        valor: Some("White"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color del texto del resto de paneles.",
    },

    Parametro {
        nombre: "LINEAS_SUP_INF_COLOR_FONDO",
        valor: Some("Black"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color de fondo de las líneas.",
    },
    Parametro {
        nombre: "LINEAS_SUP_INF_COLOR_TEXTO",
        valor: Some("White"),
        tipo: TIPO_EDITABLE,
        descripcion: "Color del texto de las líneas superior e inferior.",
    },

    Parametro {
        nombre: PARAM_PANEL_ESTRUCTURA_ANCHO,
        valor: Some("35"),
        tipo: TIPO_EDITABLE,
        descripcion: "Ancho del panel \"Estructura\" en % (Mín. 30% / Máx. 50%)",
    },
    Parametro {
        nombre: PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO,
        valor: Some("65"),
        tipo: TIPO_EDITABLE,
        descripcion: "Ancho de los paneles \"Notas y vista\" en % (Mín. 50% / Máx. 70%)",
    },

    Parametro {
        nombre: PARAM_PANEL_NOTAS_ALTO,
        valor: Some("35"),
        tipo: TIPO_EDITABLE,
        descripcion: "Alto del panel \"Notas\" en % (Mín. 30% / Máx. 50%)",
    },
    Parametro {
        nombre: PARAM_PANEL_VISTA_NOTA_ALTO,
        valor: Some("65"),
        tipo: TIPO_EDITABLE,
        descripcion: "Alto del panel \"Vista de la Nota\" en % (Mín. 50% / Máx. 70%)",
    },

    Parametro {
        nombre: PARAM_ANCHO_EDICION_NOTAS,
        valor: Some("84"),
        tipo: TIPO_EDITABLE,
        descripcion: "Ancho del panel para editar la nota (Mín. 80 caracteres)",
    },
    Parametro {
        nombre: PARAM_ALTO_EDICION_NOTAS,
        valor: Some("20"),
        tipo: TIPO_EDITABLE,
        descripcion: "Alto del panel para editar la nota (Mín. 20 caracteres)",
    },
];

// ======================================================
// Proporciones de los paneles (en %), leídas de
// TB_PREFERENCIAS. Cada pareja suma 100:
//   - ancho: Estructura + (Notas y Vista de la Nota);
//   - alto:  Notas + Vista de la Nota.
// ======================================================

pub const PARAM_PANEL_ESTRUCTURA_ANCHO: &str = "PANEL_ESTRUCTURA_ANCHO";
pub const PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO: &str = "PANEL_NOTAS_VISTA_NOTA_ANCHO";
pub const PARAM_PANEL_NOTAS_ALTO: &str = "PANEL_NOTAS_ALTO";
pub const PARAM_PANEL_VISTA_NOTA_ALTO: &str = "PANEL_VISTA_NOTA_ALTO";

#[derive(Clone, Copy)]
pub struct Proporciones {
    pub estructura_ancho: u16,
    pub notas_vista_nota_ancho: u16,
    pub notas_alto: u16,
    pub vista_nota_alto: u16,
}

impl Default for Proporciones {
    fn default() -> Self {
        Self {
            estructura_ancho: config::PANEL_ESTRUCTURA_ANCHO,
            notas_vista_nota_ancho: 100 - config::PANEL_ESTRUCTURA_ANCHO,
            notas_alto: config::PANEL_NOTAS_ALTO,
            vista_nota_alto: 100 - config::PANEL_NOTAS_ALTO,
        }
    }
}

//
// Lee las proporciones de `ruta`. Devuelve también los
// parámetros que no se han podido usar tal cual (vacío si
// todo está bien). En la base de datos no se cambia nada.
//
pub fn leer_proporciones(ruta: &Path) -> (Proporciones, Vec<String>) {

    let mut problemas = Vec::new();

    let (estructura_ancho, notas_vista_nota_ancho) = leer_pareja(
        ruta,
        PARAM_PANEL_ESTRUCTURA_ANCHO,
        PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO,
        config::PANEL_ESTRUCTURA_ANCHO_MIN,
        config::PANEL_ESTRUCTURA_ANCHO_MAX,
        config::PANEL_ESTRUCTURA_ANCHO,
        &mut problemas,
    );

    let (notas_alto, vista_nota_alto) = leer_pareja(
        ruta,
        PARAM_PANEL_NOTAS_ALTO,
        PARAM_PANEL_VISTA_NOTA_ALTO,
        config::PANEL_NOTAS_ALTO_MIN,
        config::PANEL_NOTAS_ALTO_MAX,
        config::PANEL_NOTAS_ALTO,
        &mut problemas,
    );

    (
        Proporciones {
            estructura_ancho,
            notas_vista_nota_ancho,
            notas_alto,
            vista_nota_alto,
        },
        problemas,
    )
}

//
// Una pareja (`primero` entre `min` y `max`, `segundo` =
// 100 - `primero`):
//   - si `primero` es válido, manda él;
//   - si no, pero `segundo` sí lo es, se usa `segundo`;
//   - si ninguno lo es, el valor por defecto.
// Cada valor que no se usa tal cual (no es un número, se
// sale de su rango o la pareja no suma 100) se anota en
// `problemas`.
//
fn leer_pareja(
    ruta: &Path,
    primero: &str,
    segundo: &str,
    min: u16,
    max: u16,
    por_defecto: u16,
    problemas: &mut Vec<String>,
) -> (u16, u16) {

    let leer = |parametro: &str| {
        leer_parametro(ruta, parametro)
            .and_then(|valor| valor.trim().parse::<u16>().ok())
    };

    let valor_1 = leer(primero).filter(|v| (min..=max).contains(v));
    let valor_2 = leer(segundo).filter(|v| (100 - max..=100 - min).contains(v));

    let usado = match (valor_1, valor_2) {
        (Some(v), _) => v,
        (None, Some(v)) => 100 - v,
        (None, None) => por_defecto,
    };

    if valor_1 != Some(usado) {
        problemas.push(primero.to_string());
    }

    if valor_2 != Some(100 - usado) {
        problemas.push(segundo.to_string());
    }

    (usado, 100 - usado)
}

// ======================================================
// Tamaño (en columnas y filas del terminal) de los
// paneles en modo editar Nota, leído de TB_PREFERENCIAS.
// ======================================================

pub const PARAM_ANCHO_EDICION_NOTAS: &str = "ANCHO_EDICION_NOTAS";
pub const PARAM_ALTO_EDICION_NOTAS: &str = "ALTO_EDICION_NOTAS";

#[derive(Clone, Copy)]
pub struct EdicionNotas {
    pub ancho: u16,
    pub alto: u16,
}

impl Default for EdicionNotas {
    fn default() -> Self {
        Self {
            ancho: config::ANCHO_EDICION_NOTAS,
            alto: config::ALTO_EDICION_NOTAS,
        }
    }
}

//
// Lee el tamaño de edición de `ruta`. Un valor que no es
// un número entero o es menor que su mínimo (80 de ancho,
// 20 de alto) se cambia por el de config.rs y se anota en la lista devuelta. En la base
// de datos no se cambia nada.
//
pub fn leer_edicion_notas(ruta: &Path) -> (EdicionNotas, Vec<String>) {

    let mut problemas = Vec::new();

    let mut leer = |parametro: &str, minimo: u16, por_defecto: u16| {
        let leido = leer_parametro(ruta, parametro)
            .and_then(|valor| valor.trim().parse::<u16>().ok())
            .filter(|&valor| valor >= minimo);

        leido.unwrap_or_else(|| {
            problemas.push(parametro.to_string());
            por_defecto
        })
    };

    let edicion = EdicionNotas {
        ancho: leer(
            PARAM_ANCHO_EDICION_NOTAS,
            config::ANCHO_EDICION_NOTAS_MIN,
            config::ANCHO_EDICION_NOTAS,
        ),
        alto: leer(
            PARAM_ALTO_EDICION_NOTAS,
            config::ALTO_EDICION_NOTAS_MIN,
            config::ALTO_EDICION_NOTAS,
        ),
    };

    (edicion, problemas)
}

// ======================================================
// Colores de los paneles, leídos de TB_PREFERENCIAS.
// Valores válidos: los nombres de color de Ratatui
// (Black, Red, Green, Yellow, Blue, Magenta, Cyan, Gray,
// DarkGray, LightRed, LightGreen, LightYellow, LightBlue,
// LightMagenta, LightCyan, White; sin distinguir
// mayúsculas), "#RRGGBB" y "Reset" (el color del
// terminal). Sin base de datos abierta, todo Reset.
//   - estructura: panel Estructura y panel "Destino";
//   - notas, vista_nota: sus paneles;
//   - informativo: el resto (ayuda, ventanas y avisos);
//   - lineas_sup_inf: líneas superior e inferior.
// ======================================================

#[derive(Clone, Copy, Default)]
pub struct ColoresPanel {
    pub fondo: Color,
    pub texto: Color,
}

impl ColoresPanel {
    pub fn estilo(&self) -> Style {
        Style::new().fg(self.texto).bg(self.fondo)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Colores {
    pub estructura: ColoresPanel,
    pub notas: ColoresPanel,
    pub vista_nota: ColoresPanel,
    pub edicion_nota: ColoresPanel,
    pub informativo: ColoresPanel,
    pub lineas_sup_inf: ColoresPanel,
}

//
// Lee los colores de `ruta`. Un valor que no es un color
// válido se cambia por el valor inicial del parámetro
// (PARAMETROS) y se anota en la lista devuelta. En la
// base de datos no se cambia nada.
//
pub fn leer_colores(ruta: &Path) -> (Colores, Vec<String>) {

    let mut problemas = Vec::new();

    let mut leer = |prefijo: &str| ColoresPanel {
        fondo: leer_color(ruta, &format!("{}_COLOR_FONDO", prefijo), &mut problemas),
        texto: leer_color(ruta, &format!("{}_COLOR_TEXTO", prefijo), &mut problemas),
    };

    let colores = Colores {
        estructura: leer("PANEL_ESTRUCTURA"),
        notas: leer("PANEL_NOTAS"),
        vista_nota: leer("PANEL_VISTA_NOTA"),
        edicion_nota: leer("PANEL_EDICION_NOTA"),
        informativo: leer("PANEL_INFORMATIVO"),
        lineas_sup_inf: leer("LINEAS_SUP_INF"),
    };

    (colores, problemas)
}

fn leer_color(
    ruta: &Path,
    parametro: &str,
    problemas: &mut Vec<String>,
) -> Color {

    let leido = leer_parametro(ruta, parametro)
        .and_then(|valor| Color::from_str(valor.trim()).ok());

    if let Some(color) = leido {
        return color;
    }

    problemas.push(parametro.to_string());

    PARAMETROS
        .iter()
        .find(|p| p.nombre == parametro)
        .and_then(|p| p.valor)
        .and_then(|valor| Color::from_str(valor).ok())
        .unwrap_or(Color::Reset)
}

// ======================================================
// Ajustes / Preferencias (Ctrl + p): los parámetros
// editables (TIPO 1) de la base de datos activa, con su
// descripción, en el orden de PARAMETROS.
// ======================================================

pub struct Preferencia {
    pub nombre: String,
    pub descripcion: String,
    pub valor: String,
}

pub fn leer_preferencias_editables() -> Result<Vec<Preferencia>, Box<dyn std::error::Error>> {

    let conn = abrir_conexion()?;

    let mut consulta = conn.prepare(
        "
        SELECT PARAMETRO, VALOR, DESCRIPCION
        FROM TB_PREFERENCIAS
        WHERE TIPO = ?1
        ",
    )?;

    let mut preferencias = consulta
        .query_map([TIPO_EDITABLE], |row| {
            Ok(Preferencia {
                nombre: row.get(0)?,
                valor: row.get(1)?,
                descripcion: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    //
    // Primero los de PARAMETROS, en su orden; los que no
    // están (no debería haber), al final por su nombre.
    //
    let orden = |nombre: &str| {
        PARAMETROS
            .iter()
            .position(|parametro| parametro.nombre == nombre)
            .unwrap_or(PARAMETROS.len())
    };

    preferencias.sort_by(|a, b| {
        orden(&a.nombre)
            .cmp(&orden(&b.nombre))
            .then_with(|| a.nombre.cmp(&b.nombre))
    });

    Ok(preferencias)
}

//
// Comprueba el valor de un parámetro editable antes de
// guardarlo. Devuelve el valor tal como se guardará (sin
// espacios a los lados) o el motivo por el que no vale.
// Las parejas de porcentajes se comprueban aparte
// (`rango_porcentaje`).
//
pub fn comprobar_preferencia(nombre: &str, valor: &str) -> Result<String, String> {

    let valor = valor.trim();

    if nombre == PARAM_BD_DESCRIPCION {
        if valor.is_empty() {
            return Err("La descripción no puede estar vacía.".to_string());
        }
        return Ok(valor.to_string());
    }

    if es_color(nombre) {
        return comprobar_color(valor);
    }

    let minimo = match nombre {
        PARAM_ANCHO_EDICION_NOTAS => Some(config::ANCHO_EDICION_NOTAS_MIN),
        PARAM_ALTO_EDICION_NOTAS => Some(config::ALTO_EDICION_NOTAS_MIN),
        _ => None,
    };

    if let Some(minimo) = minimo {
        return match valor.parse::<u16>() {
            Ok(numero) if numero >= minimo => Ok(numero.to_string()),
            Ok(_) => Err(format!("El valor mínimo es {}.", minimo)),
            Err(_) => Err("Debe ser un número entero, sin decimales.".to_string()),
        };
    }

    if let Some((min, max)) = rango_porcentaje(nombre) {
        return match valor.parse::<u16>() {
            Ok(numero) if (min..=max).contains(&numero) => Ok(numero.to_string()),
            _ => Err(format!("Debe ser un número entero entre {} y {}.", min, max)),
        };
    }

    Ok(valor.to_string())
}

//
// Un color vale si es hexadecimal con "#" delante
// (#RRGGBB) o uno del Menú colores (COLORES_SELECTOR, sin
// importar mayúsculas, espacios, "-" ni "_"); este se
// devuelve escrito como en el menú.
//
fn comprobar_color(valor: &str) -> Result<String, String> {

    if let Some(hexadecimal) = valor.strip_prefix('#') {
        if hexadecimal.len() == 6 && hexadecimal.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(valor.to_string());
        }
    } else {
        let normalizar = |texto: &str| {
            texto
                .chars()
                .filter(|c| !matches!(c, ' ' | '-' | '_'))
                .collect::<String>()
                .to_lowercase()
        };

        let buscado = normalizar(valor);

        if let Some(color) = crate::app::COLORES_SELECTOR
            .iter()
            .find(|color| normalizar(color) == buscado)
        {
            return Ok(color.to_string());
        }
    }

    Err(format!(
        "'{}' no vale: debe ser #RRGGBB (hexadecimal) o un color del Menú colores.",
        valor
    ))
}

// Si el parámetro es un color (PANEL_..._COLOR_FONDO / _TEXTO).
pub fn es_color(nombre: &str) -> bool {
    nombre.contains("_COLOR_")
}

//
// Parejas de porcentajes que suman 100: (primero,
// segundo). Al guardar, el que se ha cambiado manda y el
// otro pasa a ser 100 - él.
//
pub const PAREJAS_PORCENTAJE: [(&str, &str); 2] = [
    (PARAM_PANEL_ESTRUCTURA_ANCHO, PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO),
    (PARAM_PANEL_NOTAS_ALTO, PARAM_PANEL_VISTA_NOTA_ALTO),
];

// Rango (mínimo, máximo) de un porcentaje de PAREJAS_PORCENTAJE.
pub fn rango_porcentaje(nombre: &str) -> Option<(u16, u16)> {
    let estructura = (config::PANEL_ESTRUCTURA_ANCHO_MIN, config::PANEL_ESTRUCTURA_ANCHO_MAX);
    let notas = (config::PANEL_NOTAS_ALTO_MIN, config::PANEL_NOTAS_ALTO_MAX);
    let complementario = |(min, max): (u16, u16)| (100 - max, 100 - min);

    match nombre {
        PARAM_PANEL_ESTRUCTURA_ANCHO => Some(estructura),
        PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO => Some(complementario(estructura)),
        PARAM_PANEL_NOTAS_ALTO => Some(notas),
        PARAM_PANEL_VISTA_NOTA_ALTO => Some(complementario(notas)),
        _ => None,
    }
}

//
// Guarda los valores (parámetro, valor) en la base de
// datos activa, todos en la misma transacción. Si alguno
// cambia, también ULTIMA_ACTUALIZACION_DB; guardar sin
// cambiar nada no la toca.
//
pub fn guardar_preferencias(valores: &[(String, String)]) -> Result<(), Box<dyn std::error::Error>> {

    let mut conn = abrir_conexion()?;
    let tx = conn.transaction()?;

    let mut cambiado = false;

    for (parametro, valor) in valores {
        let anterior: Option<String> = tx
            .query_row(
                "SELECT VALOR FROM TB_PREFERENCIAS WHERE PARAMETRO = ?1",
                [parametro],
                |row| row.get(0),
            )
            .ok();

        if anterior.as_deref() != Some(valor.as_str()) {
            guardar_preferencia(&tx, parametro, valor)?;
            cambiado = true;
        }
    }

    if cambiado {
        marcar_actualizacion(&tx)?;
    }

    tx.commit()?;

    Ok(())
}

// Descripción y tipo de un parámetro de PARAMETROS.
fn datos_parametro(nombre: &str) -> (&'static str, i64) {
    PARAMETROS
        .iter()
        .find(|parametro| parametro.nombre == nombre)
        .map(|parametro| (parametro.descripcion, parametro.tipo))
        .unwrap_or(("", TIPO_INTERNO))
}

// ======================================================
// Base de datos activa. Sin ninguna abierta, SAN arranca
// con la pantalla vacía y `abrir_conexion` falla.
// ======================================================

static BD_ACTIVA: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn abrir_conexion() -> Result<Connection, Box<dyn std::error::Error>> {

    let ruta = BD_ACTIVA
        .lock()
        .map_err(|_| "base de datos activa no disponible")?
        .clone()
        .ok_or("no hay ninguna base de datos abierta")?;

    //
    // Sin SQLITE_OPEN_CREATE: si el fichero ha
    // desaparecido no se crea uno vacío.
    //
    let conn = Connection::open_with_flags(
        ruta,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;

    //
    // SQLite ignora las FOREIGN KEY salvo que se activen
    // en cada conexión.
    //
    conn.pragma_update(None, "foreign_keys", "ON")?;

    Ok(conn)
}

// Ruta de la base de datos activa, si hay alguna.
pub fn bd_activa() -> Option<PathBuf> {
    BD_ACTIVA.lock().ok()?.clone()
}

// ======================================================
// Bases de datos (ficheros .db) de la carpeta de SAN,
// ordenadas por nombre. Sin carpeta, ninguna.
// ======================================================

pub fn listar_bd() -> Vec<PathBuf> {

    let Ok(entradas) = fs::read_dir(config::obtener_ruta_san()) else {
        return Vec::new();
    };

    let mut ficheros: Vec<PathBuf> = entradas
        .filter_map(|entrada| entrada.ok())
        .map(|entrada| entrada.path())
        .filter(|ruta| {
            ruta.is_file()
                && ruta.extension().and_then(|e| e.to_str())
                    == Some(config::BD_EXTENSION)
        })
        .collect();

    ficheros.sort();

    ficheros
}

// ======================================================
// Nombre del fichero de una base de datos nueva (sin la
// extensión .db). Se aplican las reglas de Windows
// también en Linux, para que la .db se pueda copiar de
// uno a otro:
//   - sin los caracteres \ / : * ? " < > | ni de control,
//   - sin los nombres reservados (CON, PRN, AUX, NUL,
//     COM1-COM9 y LPT1-LPT9), con o sin extensión,
//   - como mucho 255 caracteres contando ".db".
// ======================================================

pub const CARACTERES_PROHIBIDOS: &str = "\\/:*?\"<>|";

const NOMBRE_FICHERO_MAX: usize = 255;

const NOMBRES_RESERVADOS: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL",
    "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn validar_nombre_fichero(nombre: &str) -> Result<(), String> {

    if nombre
        .chars()
        .any(|c| c.is_control() || CARACTERES_PROHIBIDOS.contains(c))
    {
        return Err(format!(
            "El nombre no puede llevar ninguno de estos caracteres: {}",
            CARACTERES_PROHIBIDOS
        ));
    }

    //
    // Windows mira la parte anterior al primer punto:
    // "con.db" y "con.txt.db" también están reservados.
    //
    let base = nombre.split('.').next().unwrap_or("").trim_end();

    if NOMBRES_RESERVADOS
        .iter()
        .any(|reservado| reservado.eq_ignore_ascii_case(base))
    {
        return Err(format!("'{}' es un nombre reservado en Windows.", base));
    }

    let largo = nombre.chars().count() + config::BD_EXTENSION.len() + 1;

    if largo > NOMBRE_FICHERO_MAX {
        return Err(format!(
            "El nombre es demasiado largo (máximo {} caracteres).",
            NOMBRE_FICHERO_MAX - config::BD_EXTENSION.len() - 1
        ));
    }

    Ok(())
}

// Nombre del fichero sin la extensión .db.
pub fn nombre_bd(ruta: &Path) -> String {
    ruta.file_stem()
        .map(|nombre| nombre.to_string_lossy().into_owned())
        .unwrap_or_default()
}

// ======================================================
// Ajustes exportados (Ajustes / Preferencias, botones
// Exportar e Importar): ficheros "nombre.sanConfig.json"
// en la carpeta de san, con este contenido:
//
//   {
//     "programa": "san",
//     "version": "26.12",
//     "ajustes": {
//       "PANEL_ESTRUCTURA_COLOR_FONDO": "Black",
//       ...
//       "PANEL_ESTRUCTURA_ANCHO": "35",
//       ...
//     }
//   }
//
// "version" es la del programa que los exportó. La
// descripción de la base de datos no se exporta.
// ======================================================

const AJUSTES_CLAVE_PROGRAMA: &str = "programa";
const AJUSTES_CLAVE_VERSION: &str = "version";
const AJUSTES_CLAVE_AJUSTES: &str = "ajustes";

// Ruta del fichero de ajustes `nombre` (sin la extensión).
pub fn ruta_ajustes(nombre: &str) -> PathBuf {
    config::obtener_ruta_san().join(format!("{}{}", nombre, config::AJUSTES_EXTENSION))
}

// Nombre del fichero de ajustes, con su extensión.
pub fn nombre_fichero(ruta: &Path) -> String {
    ruta.file_name()
        .map(|nombre| nombre.to_string_lossy().into_owned())
        .unwrap_or_default()
}

//
// Escribe `valores` (parámetro, valor) en `ruta`, creando
// la carpeta de san si no existe. Si el fichero existe, se
// sobrescribe (el aviso lo da quien llama).
//
pub fn exportar_ajustes(ruta: &Path, valores: &[(String, String)]) -> Result<(), String> {

    let mut ajustes = serde_json::Map::new();

    for (nombre, valor) in valores {
        if nombre != PARAM_BD_DESCRIPCION {
            ajustes.insert(nombre.clone(), serde_json::Value::String(valor.clone()));
        }
    }

    let mut raiz = serde_json::Map::new();
    raiz.insert(AJUSTES_CLAVE_PROGRAMA.to_string(), config::AJUSTES_PROGRAMA.into());
    raiz.insert(AJUSTES_CLAVE_VERSION.to_string(), config::VERSION_SAN.into());
    raiz.insert(AJUSTES_CLAVE_AJUSTES.to_string(), serde_json::Value::Object(ajustes));

    let texto = serde_json::to_string_pretty(&serde_json::Value::Object(raiz))
        .map_err(|e| e.to_string())?;

    if let Some(carpeta) = ruta.parent() {
        fs::create_dir_all(carpeta).map_err(|e| e.to_string())?;
    }

    fs::write(ruta, texto + "\n").map_err(|e| e.to_string())
}

//
// Ajustes leídos de un fichero: la versión del programa
// que los exportó y los valores tal cual (sin comprobar;
// los números se admiten también sin comillas). La
// descripción de la base de datos, si la hay, se ignora.
//
pub struct AjustesExportados {
    pub version: String,
    pub valores: Vec<(String, String)>,
}

pub fn leer_ajustes_exportados(ruta: &Path) -> Result<AjustesExportados, String> {

    let texto = fs::read_to_string(ruta).map_err(|e| e.to_string())?;

    let raiz: serde_json::Value = serde_json::from_str(&texto)
        .map_err(|_| "El fichero no es un JSON válido.".to_string())?;

    if raiz.get(AJUSTES_CLAVE_PROGRAMA).and_then(|v| v.as_str()) != Some(config::AJUSTES_PROGRAMA) {
        return Err("El fichero no es de ajustes de san.".to_string());
    }

    let version = raiz
        .get(AJUSTES_CLAVE_VERSION)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let valores = raiz
        .get(AJUSTES_CLAVE_AJUSTES)
        .and_then(|v| v.as_object())
        .map(|ajustes| {
            ajustes
                .iter()
                .filter(|(nombre, _)| nombre.as_str() != PARAM_BD_DESCRIPCION)
                .filter_map(|(nombre, valor)| {
                    let valor = match valor {
                        serde_json::Value::String(texto) => texto.clone(),
                        serde_json::Value::Number(numero) => numero.to_string(),
                        _ => return None,
                    };
                    Some((nombre.clone(), valor))
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(AjustesExportados { version, valores })
}

//
// Fecha de la última modificación del fichero, como las
// de la base de datos ("dd.mm.aaaa hh:mm", hora local; la
// da SQLite). None si no se puede leer.
//
pub fn fecha_fichero(ruta: &Path) -> Option<String> {

    let segundos = fs::metadata(ruta)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;

    let conn = Connection::open_in_memory().ok()?;

    conn.query_row(
        "SELECT strftime('%d.%m.%Y %H:%M', ?1, 'unixepoch', 'localtime')",
        [segundos],
        |row| row.get(0),
    )
    .ok()
}

// Ficheros de ajustes (*.sanConfig.json) de la carpeta de
// san, por orden alfabético.
pub fn listar_ajustes_exportados() -> Vec<PathBuf> {
    listar_ficheros(config::AJUSTES_EXTENSION)
}

//
// Ficheros de la carpeta de san cuyo nombre termina en
// `extension`, ordenados por nombre (ajustes exportados,
// ramas exportadas...).
//
pub fn listar_ficheros(extension: &str) -> Vec<PathBuf> {

    let Ok(entradas) = fs::read_dir(config::obtener_ruta_san()) else {
        return Vec::new();
    };

    let mut ficheros: Vec<PathBuf> = entradas
        .filter_map(|entrada| entrada.ok())
        .map(|entrada| entrada.path())
        .filter(|ruta| ruta.is_file() && nombre_fichero(ruta).ends_with(extension))
        .collect();

    ficheros.sort();

    ficheros
}

// ======================================================
// Comprueba que `ruta` es una base de datos de SAN: que
// tiene sus tablas y, en TB_PREFERENCIAS, todos los
// parámetros que usa SAN. Se abre en solo lectura. Si no
// cumple devuelve el motivo.
// ======================================================

pub fn validar_bd(ruta: &Path) -> Result<(), String> {

    let conn = Connection::open_with_flags(
        ruta,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| "no se puede abrir el fichero".to_string())?;

    for tabla in TABLAS_SAN {

        let existe: bool = conn
            .query_row(
                "
                SELECT COUNT(*) > 0
                FROM sqlite_master
                WHERE type = 'table' AND name = ?1
                ",
                [tabla],
                |row| row.get(0),
            )
            .map_err(|_| "no es una base de datos SQLite".to_string())?;

        if !existe {
            return Err(format!("falta la tabla '{}'", tabla));
        }
    }

    for (tabla, campo) in CAMPOS_SAN {

        let existe: bool = conn
            .query_row(
                "
                SELECT COUNT(*) > 0
                FROM pragma_table_info(?1)
                WHERE name = ?2
                ",
                (tabla, campo),
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;

        if !existe {
            return Err(format!(
                "falta el campo '{}' en '{}'",
                campo, tabla
            ));
        }
    }

    let parametros = PARAMETROS
        .iter()
        .map(|parametro| parametro.nombre);

    for parametro in parametros {

        let existe: bool = conn
            .query_row(
                "
                SELECT COUNT(*) > 0
                FROM TB_PREFERENCIAS
                WHERE PARAMETRO = ?1
                ",
                [parametro],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;

        if !existe {
            return Err(format!(
                "falta el parámetro '{}' en TB_PREFERENCIAS",
                parametro
            ));
        }
    }

    Ok(())
}

// Valor de BD_DESCRIPCION, si se puede leer.
pub fn leer_descripcion(ruta: &Path) -> Option<String> {
    leer_parametro(ruta, PARAM_BD_DESCRIPCION)
}

// Valor de ULTIMA_ACTUALIZACION_DB, si se puede leer.
pub fn leer_ultima_actualizacion(ruta: &Path) -> Option<String> {
    leer_parametro(ruta, PARAM_ULTIMA_ACTUALIZACION)
}

// VALOR de un parámetro de TB_PREFERENCIAS, abriendo
// `ruta` en solo lectura.
fn leer_parametro(ruta: &Path, parametro: &str) -> Option<String> {

    let conn = Connection::open_with_flags(
        ruta,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;

    conn.query_row(
        "SELECT VALOR FROM TB_PREFERENCIAS WHERE PARAMETRO = ?1",
        [parametro],
        |row| row.get(0),
    )
    .ok()
}

// ======================================================
// Abre `ruta` como base de datos activa: la valida, la
// pone al día (`migrar`) y desde ese momento todas las
// conexiones van a ella.
// ======================================================

pub fn activar_bd(ruta: &Path) -> Result<(), String> {

    validar_bd(ruta)?;

    let mut conn = Connection::open_with_flags(
        ruta,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())?;

    migrar(&mut conn).map_err(|e| e.to_string())?;
    corregir_descripciones(&conn).map_err(|e| e.to_string())?;
    corregir_version(&conn).map_err(|e| e.to_string())?;

    *BD_ACTIVA
        .lock()
        .map_err(|_| "base de datos activa no disponible".to_string())? =
        Some(ruta.to_path_buf());

    Ok(())
}

// ======================================================
// Crea la base de datos `nombre`.db en la carpeta de SAN
// (que se crea si no existe), con todo el esquema, y
// guarda BD_VERSION y BD_DESCRIPCION. No la activa.
// ======================================================

pub fn crear_bd(
    nombre: &str,
    descripcion: &str,
) -> Result<PathBuf, Box<dyn std::error::Error>> {

    let carpeta = config::obtener_ruta_san();

    fs::create_dir_all(&carpeta)?;

    let ruta = carpeta.join(format!(
        "{}.{}",
        nombre,
        config::BD_EXTENSION
    ));

    if ruta.exists() {
        return Err(format!(
            "ya existe la base de datos '{}'",
            nombre
        ).into());
    }

    let mut conn = Connection::open(&ruta)?;

    let resultado = (|| -> Result<(), Box<dyn std::error::Error>> {

        conn.pragma_update(None, "foreign_keys", "ON")?;

        migrar(&mut conn)?;

        let tx = conn.transaction()?;

        guardar_preferencia(&tx, PARAM_BD_VERSION, config::VERSION_SAN)?;
        guardar_preferencia(&tx, PARAM_BD_DESCRIPCION, descripcion)?;
        guardar_preferencia(&tx, PARAM_FECHA_CREACION, &fecha_actual(&tx)?)?;
        marcar_actualizacion(&tx)?;

        tx.commit()?;

        Ok(())
    })();

    //
    // Si algo falla no se deja un fichero a medias.
    //
    if let Err(e) = resultado {
        drop(conn);
        let _ = fs::remove_file(&ruta);
        return Err(e);
    }

    Ok(ruta)
}

// ======================================================
// Crea o pone al día el esquema según `user_version`.
// ======================================================

// ======================================================
// Descripciones de TB_PREFERENCIAS corregidas después de
// crear algunas bases de datos: (parámetro, texto
// antiguo). Al abrir una base de datos, si el parámetro
// tiene todavía el texto antiguo se cambia por el de
// PARAMETROS; si alguien lo ha cambiado a mano, se deja.
// ======================================================

const DESCRIPCIONES_ANTIGUAS: [(&str, &str); 18] = [
    (
        PARAM_BD_VERSION,
        "Versión de la BB.DD. Puesta por el programador.",
    ),
    (
        PARAM_ANCHO_EDICION_NOTAS,
        "Ancho del panel para editar la Nota. Min. 80 caracteres",
    ),
    (
        PARAM_ALTO_EDICION_NOTAS,
        "Alto del panel para editar la Nota. Min. 20 caracteres",
    ),
    (
        "LINEAS_SUP_INF_COLOR_FONDO",
        "Color de fondo de las líneas superior e inferior.",
    ),
    (
        PARAM_ANCHO_EDICION_NOTAS,
        "Ancho de los paneles en modo editar Nota. Min. 80 caracteres",
    ),
    (
        PARAM_ALTO_EDICION_NOTAS,
        "Alto de los paneles en modo editar Nota. Min. 20 caracteres",
    ),
    (
        PARAM_PANEL_ESTRUCTURA_ANCHO,
        "Ancho del panel \"Estructura\" en %. Min. 30% / Max. 50%",
    ),
    (
        PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO,
        "Ancho de los paneles \"Notas y vista\" en %. Min. 50% / Max. 70%",
    ),
    (
        PARAM_PANEL_NOTAS_ALTO,
        "Alto del panel \"Notas\" en %. Min. 30% / Max. 50%",
    ),
    (
        PARAM_PANEL_VISTA_NOTA_ALTO,
        "Alto del panel \"Vista de la Nota\" en %. Min. 50% / Max. 70%",
    ),
    (
        PARAM_ANCHO_EDICION_NOTAS,
        "Ancho del panel para editar la nota. Min. 80 caracteres",
    ),
    (
        PARAM_ALTO_EDICION_NOTAS,
        "Alto del panel para editar la nota. Min. 20 caracteres",
    ),
    (
        PARAM_PANEL_ESTRUCTURA_ANCHO,
        "Ancho del panel \"Estructura\" en % (Min. 30% / Max. 50%)",
    ),
    (
        PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO,
        "Ancho de los paneles \"Notas y vista\" en % (Min. 50% / Max. 70%)",
    ),
    (
        PARAM_PANEL_NOTAS_ALTO,
        "Alto del panel \"Notas\" en % (Min. 30% / Max. 50%)",
    ),
    (
        PARAM_PANEL_VISTA_NOTA_ALTO,
        "Alto del panel \"Vista de la Nota\" en % (Min. 50% / Max. 70%)",
    ),
    (
        PARAM_ANCHO_EDICION_NOTAS,
        "Ancho del panel para editar la nota (Min. 80 caracteres)",
    ),
    (
        PARAM_ALTO_EDICION_NOTAS,
        "Alto del panel para editar la nota (Min. 20 caracteres)",
    ),
];

fn corregir_descripciones(
    conn: &Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    for (parametro, antigua) in DESCRIPCIONES_ANTIGUAS {
        let (nueva, _) = datos_parametro(parametro);

        conn.execute(
            "
            UPDATE TB_PREFERENCIAS
            SET DESCRIPCION = ?1
            WHERE PARAMETRO = ?2 AND DESCRIPCION = ?3
            ",
            (nueva, parametro, antigua),
        )?;
    }

    Ok(())
}

//
// BD_VERSION antiguas, cambiadas al homogeneizar las
// versiones (26.11 en todas): al abrir una base de datos
// con alguna de ellas se pone VERSION_CORREGIDA (la
// versión del programa con la que se crearon). Es fija y
// no config::VERSION_SAN, para que al subir de versión no
// cambie la de las bases creadas con la 26.11.
//
const VERSIONES_ANTIGUAS: [&str; 1] = ["2026.11"];

const VERSION_CORREGIDA: &str = "26.11";

fn corregir_version(
    conn: &Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    for antigua in VERSIONES_ANTIGUAS {
        conn.execute(
            "
            UPDATE TB_PREFERENCIAS
            SET VALOR = ?1
            WHERE PARAMETRO = ?2 AND VALOR = ?3
            ",
            (VERSION_CORREGIDA, PARAM_BD_VERSION, antigua),
        )?;
    }

    Ok(())
}

fn migrar(
    conn: &mut Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    let version: i64 = conn.pragma_query_value(
        None,
        "user_version",
        |row| row.get(0),
    )?;

    if version >= VERSION_ESQUEMA {
        return Ok(());
    }

    //
    // Todo el esquema se crea en una única transacción:
    // o se crea completo o no se crea nada.
    //
    let tx = conn.transaction()?;

    if version < 1 {
        crear_tb_arbol(&tx)?;
        crear_tb_notas(&tx)?;
        crear_tb_preferencias(&tx)?;

        insertar_root(&tx)?;
        tree::obtener_o_crear_eliminadas(&tx)?;
        insertar_preferencias_iniciales(&tx)?;
    }

    tx.pragma_update(None, "user_version", VERSION_ESQUEMA)?;

    tx.commit()?;

    Ok(())
}

fn crear_tb_arbol(
    conn: &Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    conn.execute(
        "
        CREATE TABLE IF NOT EXISTS TB_ARBOL (
            ID_ARBOL    INTEGER PRIMARY KEY,
            ID_PADRE    INTEGER,
            ICONO_RAMA  TEXT NOT NULL,
            TEXTO_RAMA  TEXT NOT NULL,
            --
            -- 0 = expandida, 1 = contraída.
            --
            ESTADO_RAMA INTEGER NOT NULL DEFAULT 0,

            FOREIGN KEY (ID_PADRE)
                REFERENCES TB_ARBOL(ID_ARBOL)
        )
        ",
        [],
    )?;

    Ok(())
}

fn crear_tb_notas(
    conn: &Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    conn.execute(
        "
        CREATE TABLE IF NOT EXISTS TB_NOTAS (
            ID_ARBOL                INTEGER NOT NULL,
            ID_NOTA                 INTEGER PRIMARY KEY,

            TITULO_NOTA             TEXT NOT NULL,
            TEXTO_NOTA              TEXT,

            FECHA_CREADA_NOTA       TEXT NOT NULL,
            FECHA_MODIFICADA_NOTA   TEXT NOT NULL,

            FOREIGN KEY (ID_ARBOL)
                REFERENCES TB_ARBOL(ID_ARBOL)
        )
        ",
        [],
    )?;

    Ok(())
}

fn crear_tb_preferencias(
    conn: &Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    conn.execute(
        "
        CREATE TABLE IF NOT EXISTS TB_PREFERENCIAS (
            PARAMETRO   TEXT PRIMARY KEY,
            VALOR       TEXT NOT NULL,
            --
            -- Texto que explica el parámetro (se mostrará en
            -- Ajustes, Ctrl + p).
            --
            DESCRIPCION TEXT NOT NULL DEFAULT '',
            --
            -- 0 = interno, 1 = editable por el usuario.
            --
            TIPO        INTEGER NOT NULL DEFAULT 1
        )
        ",
        [],
    )?;

    Ok(())
}

fn insertar_root(
    conn: &Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    //
    // OR IGNORE: en una BBDD creada antes del control de
    // versiones el nodo raíz ya existe.
    //
    conn.execute(
        "
        INSERT OR IGNORE INTO TB_ARBOL
        (
            ID_ARBOL,
            ID_PADRE,
            ICONO_RAMA,
            TEXTO_RAMA
        )
        VALUES
        (
            0,
            NULL,
            'U+1F3E0',
            'root'
        )
        ",
        [],
    )?;

    Ok(())
}

fn insertar_preferencias_iniciales(
    conn: &Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    for parametro in &PARAMETROS {

        let Some(valor) = parametro.valor else {
            continue;
        };

        conn.execute(
            "
            INSERT OR IGNORE INTO TB_PREFERENCIAS
            (
                PARAMETRO,
                VALOR,
                DESCRIPCION,
                TIPO
            )
            VALUES
            (
                ?1,
                ?2,
                ?3,
                ?4
            )
            ",
            (parametro.nombre, valor, parametro.descripcion, parametro.tipo),
        )?;
    }

    Ok(())
}

// Inserta el parámetro (con su descripción y su tipo) o,
// si ya existe, cambia solo su VALOR.
fn guardar_preferencia(
    conn: &Connection,
    parametro: &str,
    valor: &str,
) -> Result<(), Box<dyn std::error::Error>> {

    let (descripcion, tipo) = datos_parametro(parametro);

    conn.execute(
        "
        INSERT INTO TB_PREFERENCIAS
        (
            PARAMETRO,
            VALOR,
            DESCRIPCION,
            TIPO
        )
        VALUES
        (
            ?1,
            ?2,
            ?3,
            ?4
        )
        ON CONFLICT (PARAMETRO)
            DO UPDATE SET VALOR = excluded.VALOR
        ",
        (parametro, valor, descripcion, tipo),
    )?;

    Ok(())
}

// ======================================================
// Guarda en ULTIMA_ACTUALIZACION_DB la fecha y hora
// actuales (hora local), con el formato de las fechas de
// las notas: "dd.mm.yyyy hh:mm". Se llama dentro de la
// misma transacción que el cambio.
// ======================================================

pub fn marcar_actualizacion(
    conn: &Connection,
) -> Result<(), Box<dyn std::error::Error>> {

    guardar_preferencia(conn, PARAM_ULTIMA_ACTUALIZACION, &fecha_actual(conn)?)
}

// Fecha y hora actuales (hora local), "dd.mm.yyyy hh:mm".
pub fn fecha_actual(
    conn: &Connection,
) -> Result<String, Box<dyn std::error::Error>> {

    Ok(conn.query_row(
        "SELECT strftime('%d.%m.%Y %H:%M', 'now', 'localtime')",
        [],
        |row| row.get(0),
    )?)
}
