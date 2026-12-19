mod app;
mod config;
mod database;
mod teclas;
mod tree;
mod ui;

use app::{AccionMarcar, App, BotonAjustes, PanelActivo, UsoSelector};

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use ratatui::backend::CrosstermBackend;

use ratatui::crossterm::{
    cursor::{SetCursorStyle, Show},
    execute,
    queue,
    terminal::{
        enable_raw_mode,
        BeginSynchronizedUpdate,
        EndSynchronizedUpdate,
        EnterAlternateScreen,
    },
};

use ratatui::crossterm::event::{
    self,
    DisableMouseCapture,
    EnableMouseCapture,
    Event,
    KeyCode,
    KeyEventKind,
    KeyModifiers,
    MouseButton,
    MouseEventKind,
};

// ======================================================
// Parámetros de la terminal. Por norma serán
// "--clave=valor" (en minúsculas), salvo tres, que van sin
// valor. Todos van siempre solos, menos los de exportar
// e importar, que van siempre juntos (ver
// exportar_desde_terminal e importar_desde_terminal):
//
//   san --help             muestra la ayuda y termina.
//   san --ayuda            igual que --help.
//   san .                  san usa como carpeta la carpeta
//                          en curso.
//   san --rutadb=<ruta>    san usa como carpeta <ruta>, que
//                          debe ser completa y existir.
//   san --ficherodb=<ruta> san abre el fichero <ruta>, que
//                          debe existir y ser completa o
//                          "fichero.db" / "./fichero.db" (en
//                          la carpeta en curso), y usa como
//                          carpeta la del fichero.
//   san --arboldb=<ruta>   dibuja en la terminal el árbol de
//                          ramas del fichero <ruta>, todo
//                          expandido, y termina. <ruta> puede
//                          ser completa o solo el nombre de
//                          un fichero de la carpeta en curso.
//   san --ficherodb=<ruta> --ramaID=<rama>
//                          muestra las ramas de <ruta> que
//                          corresponden a <rama> (ver
//                          tree::buscar_ramas) con su ID y termina
//                          (ver mostrar_ramas_id).
//   san --exportar=<ruta> --rama=<ID> --nombre=<fichero>
//                          exporta la rama <ID> del fichero
//                          <ruta> (como en --arboldb) a
//                          <fichero>.san.json y termina.
//   san --importar=<ruta> [--rama=<ID>] --nombre=<fichero>
//                          importa <fichero>.san.json en la
//                          rama <ID> (sin --rama, en 'root')
//                          del fichero <ruta> y termina.
//
// Más de un parámetro muestra VARIOS_PARAMETROS y cualquier
// otra cosa PARAMETROS_INCORRECTOS, en ambos casos con una línea en blanco (\r\n)
// antes y después, y termina con error (1), sin abrir la
// pantalla.
// ======================================================

const PARAMETROS_INCORRECTOS: &str = "Error :: Use <san --help> o <san --ayuda> para ver su uso.";

//
// Más de un parámetro: el mismo mensaje (19.12.2026).
//
const VARIOS_PARAMETROS: &str = PARAMETROS_INCORRECTOS;

//
// Parte que se quiere de un parámetro "--clave=valor".
//
enum ParteParametro {
    Clave,
    Valor,
}

//
// Devuelve la clave o el valor de un parámetro
// "--clave=valor". El texto se corta por el primer "=", de
// modo que "--clave=a=b" da clave "clave" y valor "a=b"; si
// el valor llega entre comillas sencillas ('a=b'), se le
// quitan. Devuelve None si el texto no empieza por "--", no
// tiene "=" o la parte pedida queda vacía.
//
fn parte_parametro(texto: &str, parte: ParteParametro) -> Option<String> {
    let resto = texto.strip_prefix("--")?;
    let (clave, valor) = resto.split_once('=')?;

    let valor = if valor.len() >= 2 && valor.starts_with('\'') && valor.ends_with('\'') {
        &valor[1..valor.len() - 1]
    } else {
        valor
    };

    let elegida = match parte {
        ParteParametro::Clave => clave,
        ParteParametro::Valor => valor,
    };

    if elegida.is_empty() {
        None
    } else {
        Some(elegida.to_string())
    }
}

fn salir_con_error(mensaje: &str) -> ! {
    eprint!("\r\n{}\r\n\r\n", mensaje);
    std::process::exit(1);
}

//
// Comprueba la ruta de "--rutadb": debe ser completa
// (absoluta) y una carpeta que exista. Si no, termina con
// error. La barra final la añade config::fijar_ruta_san.
//
fn fijar_rutadb(valor: &str) {
    let ruta = std::path::PathBuf::from(valor);

    if !ruta.is_absolute() {
        salir_con_error(&format!("La ruta '{}' no es una ruta completa.", valor));
    }

    if !ruta.is_dir() {
        salir_con_error(&format!("La carpeta '{}' no existe.", valor));
    }

    config::fijar_ruta_san(ruta);
}

//
// Comprueba la ruta de "--ficherodb": debe ser completa
// (absoluta) o "./fichero.db" (ver ruta_ficherodb) y un
// fichero que exista (con cualquier
// extensión). Si no, termina con error. La carpeta del
// fichero pasa a ser la de san y el fichero se abre al
// arrancar.
//
fn fijar_ficherodb(valor: &str) {
    let ruta = ruta_ficherodb(valor);

    if !ruta.is_file() {
        salir_con_error(&format!("El fichero '{}' no existe.", valor));
    }

    if let Some(carpeta) = ruta.parent() {
        config::fijar_ruta_san(carpeta.to_path_buf());
    }

    config::fijar_fichero_inicial(ruta);
}

//
// Ruta de la base de datos en "--ficherodb", "--arboldb"
// y "--exportar": completa, o "fichero.db" o
// "./fichero.db" (".\" también en Windows) para un
// fichero de la carpeta en curso. Cualquier otra cosa
// (carpetas sin ruta completa) termina con error.
//
fn ruta_ficherodb(valor: &str) -> std::path::PathBuf {
    let ruta = std::path::PathBuf::from(valor);

    if ruta.is_absolute() {
        return ruta;
    }

    let nombre = valor
        .strip_prefix("./")
        .or_else(|| valor.strip_prefix(&format!(".{}", std::path::MAIN_SEPARATOR)))
        .unwrap_or(valor);

    //
    // Solo el nombre del fichero (sin carpetas), con o sin
    // "./" delante.
    //
    let solo_nombre = {
        let mut partes = std::path::Path::new(nombre).components();
        matches!(
            (partes.next(), partes.next()),
            (Some(std::path::Component::Normal(_)), None)
        )
    };

    if !solo_nombre {
        salir_con_error(&format!("La ruta '{}' no es una ruta completa.", valor));
    }

    match std::env::current_dir() {
        Ok(carpeta) => carpeta.join(nombre),
        Err(error) => {
            salir_con_error(&format!("No se pudo obtener la carpeta en curso: {}", error));
        }
    }
}

//
// "--arboldb": la ruta puede ser completa o solo el nombre
// de un fichero (sin carpetas), que se busca en la carpeta
// en curso. Comprueba que el fichero exista y sea de SAN; dibuja el árbol con todas las
// ramas expandidas y termina, sin abrir la pantalla. Con
// una línea en blanco antes y después, como la ayuda.
//
fn dibujar_arboldb(valor: &str) -> ! {
    let ruta = ruta_bd_terminal(valor);

    match tree::lineas_arbol(&ruta) {
        Ok(lineas) => {
            let mut texto = String::from("\r\n");

            for linea in &lineas {
                texto.push_str(&format!("{}\r\n", linea));
            }

            texto.push_str("\r\n");

            print!("{}", texto);
            std::process::exit(0);
        }
        Err(error) => {
            salir_con_error(&format!("No se pudo leer el árbol de '{}': {}", valor, error));
        }
    }
}

//
// Ruta de la base de datos de "--arboldb", "--exportar",
// "--importar" y "--ramaID" (ver ruta_ficherodb). Comprueba que el
// fichero exista y sea de SAN; si no, termina con error.
//
fn ruta_bd_terminal(valor: &str) -> std::path::PathBuf {
    let ruta = ruta_ficherodb(valor);

    if !ruta.is_file() {
        salir_con_error(&format!("El fichero '{}' no existe.", valor));
    }

    if let Err(motivo) = database::validar_bd(&ruta) {
        salir_con_error(&format!(
            "El fichero '{}' no es una base de datos de SAN ({}).",
            valor, motivo
        ));
    }

    ruta
}

//
// Parámetros para exportar desde la terminal (van los tres
// juntos y en cualquier orden).
//
const PARAMETROS_EXPORTAR: [&str; 3] = ["exportar", "rama", "nombre"];

const FALTAN_PARAMETROS_EXPORTAR: &str = PARAMETROS_INCORRECTOS;

//
// true si alguno de los parámetros es de exportar.
//
fn es_exportar(parametros: &[std::ffi::OsString]) -> bool {
    parametros.iter().any(|parametro| {
        parte_parametro(parametro.to_str().unwrap_or(""), ParteParametro::Clave)
            .is_some_and(|clave| PARAMETROS_EXPORTAR.contains(&clave.as_str()))
    })
}

//
// san --exportar=<.db> --rama=<ID> --nombre=<fichero>
//
//   - Tienen que estar los tres, una sola vez cada uno y
//     sin ningún otro; si no, FALTAN_PARAMETROS_EXPORTAR.
//   - --exportar: la base de datos, como en --arboldb.
//   - --rama: el ID de la rama (se obtiene con --ramaID),
//     así no hay equívocos con nombres repetidos. Si no es
//     un número, avisa; si no existe o está en la
//     papelera, avisa de que no existe. 0 es 'root'.
//   - --nombre: con ruta, ahí; solo el nombre, en la
//     carpeta en curso. Si no termina en ".san.json" se
//     añade. Si el fichero existe, se sobrescribe.
//
// ✅ y código 0 si se exporta; 🚨 y código 1 si no.
//
fn exportar_desde_terminal(parametros: &[std::ffi::OsString]) -> ! {
    let mut valores: [Option<String>; 3] = [None, None, None];

    for parametro in parametros {
        let texto = parametro.to_str().unwrap_or("");
        let clave = parte_parametro(texto, ParteParametro::Clave);
        let valor = parte_parametro(texto, ParteParametro::Valor);

        let posicion = clave
            .as_deref()
            .and_then(|clave| PARAMETROS_EXPORTAR.iter().position(|p| *p == clave));

        match (posicion, valor) {
            (Some(i), Some(valor)) if valores[i].is_none() => valores[i] = Some(valor),
            _ => salir_con_error(FALTAN_PARAMETROS_EXPORTAR),
        }
    }

    let [Some(bd), Some(rama), Some(nombre)] = valores else {
        salir_con_error(FALTAN_PARAMETROS_EXPORTAR);
    };

    let ruta_bd = ruta_bd_terminal(&bd);

    if let Err(motivo) = database::activar_bd(&ruta_bd) {
        salir_con_error(&format!("{} No se pudo abrir '{}': {}", config::ICONO_ELIMINAR_RAMA, bd, motivo));
    }

    let Ok(id_arbol) = rama.trim().parse::<i64>() else {
        salir_con_error(&format!(
            "{} '--rama' debe ser el ID de la rama (un número). Puedes obtenerlo con --ramaID.",
            config::ICONO_ELIMINAR_RAMA
        ));
    };

    let elegida = match database::abrir_conexion()
        .and_then(|conn| tree::rama_por_id(&conn, id_arbol))
    {
        Ok(Some(elegida)) => elegida,
        Ok(None) => salir_con_error(&format!(
            "{} No existe la rama con ID {}.",
            config::ICONO_ELIMINAR_RAMA,
            id_arbol
        )),
        Err(error) => {
            salir_con_error(&format!("{} No se pudo leer el árbol de '{}': {}", config::ICONO_ELIMINAR_RAMA, bd, error));
        }
    };

    //
    // El fichero de destino, con la extensión.
    //
    let mut fichero = nombre.clone();

    if !fichero.to_lowercase().ends_with(&config::RAMA_EXTENSION.to_lowercase()) {
        fichero.push_str(config::RAMA_EXTENSION);
    }

    let mut destino = std::path::PathBuf::from(&fichero);

    if !destino.is_absolute() {
        match std::env::current_dir() {
            Ok(carpeta) => destino = carpeta.join(&destino),
            Err(error) => {
                salir_con_error(&format!("No se pudo obtener la carpeta en curso: {}", error));
            }
        }
    }

    match tree::exportar_rama(elegida.id_arbol, &destino) {
        Ok((ramas, notas)) => {
            print!(
                "\r\n{} Rama '{}' exportada a '{}' ({} {} y {} {}).\r\n\r\n",
                config::ICONO_OK,
                elegida.ruta,
                destino.display(),
                ramas,
                if ramas == 1 { "rama" } else { "ramas" },
                notas,
                if notas == 1 { "nota" } else { "notas" },
            );
            std::process::exit(0);
        }
        Err(error) => {
            salir_con_error(&format!(
                "{} Error al exportar la rama '{}': {}",
                config::ICONO_ELIMINAR_RAMA,
                elegida.ruta,
                error
            ));
        }
    }
}

//
// Parámetros para importar desde la terminal (en
// cualquier orden; --rama puede faltar).
//
const PARAMETROS_IMPORTAR: [&str; 3] = ["importar", "rama", "nombre"];

const FALTAN_PARAMETROS_IMPORTAR: &str = PARAMETROS_INCORRECTOS;

//
// true si alguno de los parámetros es "--importar".
//
fn es_importar(parametros: &[std::ffi::OsString]) -> bool {
    parametros.iter().any(|parametro| {
        parte_parametro(parametro.to_str().unwrap_or(""), ParteParametro::Clave)
            .is_some_and(|clave| clave == "importar")
    })
}

//
// san --importar=<.db> [--rama=<ID>] --nombre=<fichero>
//
//   - --importar y --nombre tienen que estar, una sola vez
//     cada uno y sin ningún otro parámetro (salvo --rama);
//     si no, FALTAN_PARAMETROS_IMPORTAR.
//   - --importar: la base de datos, como en --arboldb.
//   - --rama: el ID de la rama de destino (se obtiene con
//     --ramaID). Sin --rama, 'root' (ID 0). Si no es un
//     número, avisa; si no existe, avisa. En la papelera
//     no se importa (lo comprueba tree::importar_rama).
//   - --nombre: el fichero exportado; con ruta, ahí; solo
//     el nombre, en la carpeta en curso. Si no termina en
//     ".san.json" se añade. Tiene que existir.
//
// Importa como Ctrl + l (tree::importar_rama): o todo o
// nada. ✅ y código 0 si se importa; 🚨 y código 1 si no.
//
fn importar_desde_terminal(parametros: &[std::ffi::OsString]) -> ! {
    let mut valores: [Option<String>; 3] = [None, None, None];

    for parametro in parametros {
        let texto = parametro.to_str().unwrap_or("");
        let clave = parte_parametro(texto, ParteParametro::Clave);
        let valor = parte_parametro(texto, ParteParametro::Valor);

        let posicion = clave
            .as_deref()
            .and_then(|clave| PARAMETROS_IMPORTAR.iter().position(|p| *p == clave));

        match (posicion, valor) {
            (Some(i), Some(valor)) if valores[i].is_none() => valores[i] = Some(valor),
            _ => salir_con_error(FALTAN_PARAMETROS_IMPORTAR),
        }
    }

    let [Some(bd), rama, Some(nombre)] = valores else {
        salir_con_error(FALTAN_PARAMETROS_IMPORTAR);
    };

    let ruta_bd = ruta_bd_terminal(&bd);

    if let Err(motivo) = database::activar_bd(&ruta_bd) {
        salir_con_error(&format!("{} No se pudo abrir '{}': {}", config::ICONO_ELIMINAR_RAMA, bd, motivo));
    }

    let id_destino = match rama {
        None => tree::ID_ARBOL_ROOT,
        Some(rama) => {
            let Ok(id) = rama.trim().parse::<i64>() else {
                salir_con_error(&format!(
                    "{} '--rama' debe ser el ID de la rama (un número). Puedes obtenerlo con --ramaID.",
                    config::ICONO_ELIMINAR_RAMA
                ));
            };
            id
        }
    };

    let destino = match database::abrir_conexion()
        .and_then(|conn| tree::rama_por_id(&conn, id_destino))
    {
        Ok(Some(destino)) => destino,
        Ok(None) => salir_con_error(&format!(
            "{} No existe la rama con ID {}.",
            config::ICONO_ELIMINAR_RAMA,
            id_destino
        )),
        Err(error) => {
            salir_con_error(&format!("{} No se pudo leer el árbol de '{}': {}", config::ICONO_ELIMINAR_RAMA, bd, error));
        }
    };

    //
    // El fichero a importar, con la extensión.
    //
    let mut fichero = nombre.clone();

    if !fichero.to_lowercase().ends_with(&config::RAMA_EXTENSION.to_lowercase()) {
        fichero.push_str(config::RAMA_EXTENSION);
    }

    let mut origen = std::path::PathBuf::from(&fichero);

    if !origen.is_absolute() {
        match std::env::current_dir() {
            Ok(carpeta) => origen = carpeta.join(&origen),
            Err(error) => {
                salir_con_error(&format!("No se pudo obtener la carpeta en curso: {}", error));
            }
        }
    }

    if !origen.is_file() {
        salir_con_error(&format!(
            "{} El fichero '{}' no existe.",
            config::ICONO_ELIMINAR_RAMA,
            origen.display()
        ));
    }

    match tree::importar_rama(&origen, id_destino) {
        Ok(importada) => {
            print!(
                "\r\n{} Rama '{}' importada en '{}' ({} {} y {} {}).\r\n\r\n",
                config::ICONO_OK,
                importada.nombre,
                destino.ruta,
                importada.ramas,
                if importada.ramas == 1 { "rama" } else { "ramas" },
                importada.notas,
                if importada.notas == 1 { "nota" } else { "notas" },
            );
            std::process::exit(0);
        }
        Err(error) => {
            salir_con_error(&format!(
                "{} No se puede importar '{}': {}",
                config::ICONO_ELIMINAR_RAMA,
                origen.display(),
                error
            ));
        }
    }
}

//
// san --ficherodb=<ruta> --ramaID=<rama> (en cualquier
// orden): <ruta> como en --ficherodb (completa o
// "./fichero.db") y además de SAN. Busca las ramas por su
// nombre (tree::buscar_ramas). Si hay una sola, escribe
// solo su ID (p. ej. "12"); si hay varias, las muestra con
// sus padres por delante y su ID:
//
//   Hay 2 ramas con el nombre 'comandos'...
//      Linux/Comandos. [ID:12]
//      Windows/comandos [ID:15]
//
// Sin ninguna, 🚨 y código 1. Solo lee la base de datos.
//
fn mostrar_ramas_id(ficherodb: &str, rama: &str) -> ! {
    let ruta = ruta_bd_terminal(ficherodb);

    let encontradas = match tree::abrir_solo_lectura(&ruta)
        .and_then(|conn| tree::buscar_ramas(&conn, rama))
    {
        Ok(encontradas) => encontradas,
        Err(error) => {
            salir_con_error(&format!(
                "{} No se pudo leer el árbol de '{}': {}",
                config::ICONO_ELIMINAR_RAMA,
                ficherodb,
                error
            ));
        }
    };

    if encontradas.is_empty() {
        salir_con_error(&format!("{} No existe la rama '{}'.", config::ICONO_ELIMINAR_RAMA, rama));
    }

    //
    // Una sola: solo su ID, sin más (para usarlo en un
    // script).
    //
    if let [unica] = encontradas.as_slice() {
        println!("{}", unica.id_arbol);
        std::process::exit(0);
    }

    let mut texto = format!(
        "\r\nHay {} {} con el nombre '{}'...\r\n",
        encontradas.len(),
        if encontradas.len() == 1 { "rama" } else { "ramas" },
        rama
    );

    for encontrada in &encontradas {
        texto.push_str(&format!("   {} [ID:{}]\r\n", encontrada.ruta, encontrada.id_arbol));
    }

    texto.push_str("\r\n");

    print!("{}", texto);
    std::process::exit(0);
}

fn leer_parametros() {
    let parametros: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();

    if es_importar(&parametros) {
        importar_desde_terminal(&parametros);
    }

    if es_exportar(&parametros) {
        exportar_desde_terminal(&parametros);
    }

    match parametros.as_slice() {
        [] => {}

        [parametro] if parametro == "--help" || parametro == "--ayuda" => {
            mostrar_ayuda();
            std::process::exit(0);
        }

        [parametro] if parametro == "." => match std::env::current_dir() {
            Ok(carpeta) => config::fijar_ruta_san(carpeta),
            Err(error) => {
                salir_con_error(&format!("No se pudo obtener la carpeta en curso: {}", error));
            }
        },

        [parametro] => {
            let texto = parametro.to_str().unwrap_or("");
            let clave = parte_parametro(texto, ParteParametro::Clave);
            let valor = parte_parametro(texto, ParteParametro::Valor);

            match (clave.as_deref(), valor) {
                (Some("rutadb"), Some(valor)) => fijar_rutadb(&valor),
                (Some("ficherodb"), Some(valor)) => fijar_ficherodb(&valor),
                (Some("arboldb"), Some(valor)) => dibujar_arboldb(&valor),
                _ => salir_con_error(PARAMETROS_INCORRECTOS),
            }
        }

        //
        // --ficherodb con --ramaID (en cualquier orden).
        //
        [primero, segundo] => {
            let par = |texto: &std::ffi::OsString| {
                let texto = texto.to_str().unwrap_or("");
                (
                    parte_parametro(texto, ParteParametro::Clave),
                    parte_parametro(texto, ParteParametro::Valor),
                )
            };

            match (par(primero), par(segundo)) {
                ((Some(a), Some(fichero)), (Some(b), Some(rama)))
                | ((Some(b), Some(rama)), (Some(a), Some(fichero)))
                    if a == "ficherodb" && b == "ramaID" =>
                {
                    mostrar_ramas_id(&fichero, &rama)
                }
                _ => salir_con_error(VARIOS_PARAMETROS),
            }
        }

        _ => salir_con_error(VARIOS_PARAMETROS),
    }
}

//
// Ayuda de "san --help" y "san --ayuda": una línea en blanco, la cabecera
// (nombre, versión y licencia), otra línea en
// blanco y el uso
// (provisional, hasta tener el texto definitivo). Con
// \r\n al final de cada fila.
//
//
// Ruta por defecto que se enseña en la ayuda (texto fijo,
// no la del equipo).
//
#[cfg(windows)]
const RUTA_AYUDA: &str = "C:\\Users\\<tu_usuario>\\san\\";

#[cfg(not(windows))]
const RUTA_AYUDA: &str = "/home/<tu_usuario>/san/";

fn mostrar_ayuda() {
    let cabecera = [
        "Simple Árbol de Notas.".to_string(),
        format!("v.{} | GNU GPLv3", config::VERSION_SAN),
    ];

    let uso = [
        "Opciones...".to_string(),
        "  san --help       Display this help.".to_string(),
        String::new(),
        "  san --ayuda      Muestra esta ayuda.".to_string(),
        String::new(),
        format!("  san              Inicia 'san' en su ruta por defecto. '{}'", RUTA_AYUDA),
        String::new(),
        "  san .            Inicia 'san' en la ruta en curso.".to_string(),
        String::new(),
        "  san --rutadb     Inicia 'san' en la ruta indicada.".to_string(),
        "                   san --rutadb=/ruta_completa/carpeta_elegida/".to_string(),
        String::new(),
        "  san --ficherodb  Inicia 'san' abriendo el fichero indicado de la ruta indicada.".to_string(),
        "                   san --ficherodb=./fichero_elegido.db o san --ficherodb=fichero_elegido.db".to_string(),
        "                   san --ficherodb=/ruta_completa/carpeta_elegida/fichero_elegido.db".to_string(),
        String::new(),
        "  san --arboldb    Dibuja en la terminal la estructura de las ramas.".to_string(),
        "                   san --arboldb=./fichero_elegido.db o san --arboldb=fichero_elegido.db".to_string(),
        "                   san --arboldb=/ruta_completa/carpeta_elegida/fichero_elegido.db".to_string(),
        String::new(),
        "  san --ramaID     Devuelve el ID de la rama a buscar, pero si hay más de una, las muestra.".to_string(),
        "                   san --ficherodb=./fichero_elegido.db --ramaID=nombre_de_la_rama".to_string(),
        "                   san --ficherodb=/ruta_completa/carpeta_elegida/fichero_elegido.db --ramaID=nombre_de_la_rama".to_string(),
        String::new(),
        "  san --exportar   Exporta una rama (con todo lo que cuelga de ella) a un fichero '.san.json'.".to_string(),
        "                   La opción de exportar requiere además '--rama' y '--nombre'.".to_string(),
        "                   san --exportar=fichero_elegido.db --rama=ID_de_la_rama --nombre=fichero_exportado".to_string(),
        "                   san --exportar=/ruta_completa/carpeta_elegida/fichero_elegido.db --rama=ID_de_la_rama --nombre=fichero_exportado".to_string(),
        String::new(),
        "  san --importar   Importa un fichero '.san.json' a la rama especificada.".to_string(),
        "                   Si no se especifica el parámetro '--rama', se importa en 'root'.".to_string(),
        "                   san --importar=fichero_elegido.db --rama=ID_de_la_rama --nombre=fichero_a_importar".to_string(),
        "                   san --importar=/ruta_completa/carpeta_elegida/fichero_elegido.db --rama=ID_de_la_rama --nombre=fichero_a_importar".to_string(),
    ];

    let mut texto = String::from("\r\n");

    for fila in &cabecera {
        texto.push_str(&format!("{}\r\n", fila));
    }

    texto.push_str("\r\n");

    for fila in &uso {
        texto.push_str(&format!("{}\r\n", fila));
    }

    texto.push_str("\r\n");

    print!("{}", texto);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {

    leer_parametros();

    let mut app = App::new();

    //
    // Se hace lo mismo que ratatui::init (modo raw,
    // pantalla alternativa y hook de pánico), pero con una
    // salida que acumula cada dibujo y lo envía de una vez.
    //
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(std::io::stdout(), DisableMouseCapture, SetCursorStyle::DefaultUserShape, Show);
        ratatui::restore();
        hook(info);
    }));

    enable_raw_mode()?;
    //
    // Ratón: clic para dar el enfoque a un panel y rueda
    // para el scroll.
    //
    execute!(std::io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;

    let salida = Salida::default();

    let mut terminal = ratatui::Terminal::new(
        CrosstermBackend::new(salida.clone()),
    )?;

    let resultado = ejecutar(
        &mut terminal,
        salida,
        &mut app,
    );

    //
    // El cursor vuelve a la forma que tenga configurada
    // el terminal y se vuelve a mostrar. Se manda directo
    // a la consola (no por Salida): si el último dibujo lo
    // dejó oculto, la terminal se quedaba sin cursor.
    //
    let _ = execute!(std::io::stdout(), DisableMouseCapture, SetCursorStyle::DefaultUserShape, Show);

    ratatui::restore();

    resultado
}

//
// Terminal de SAN: ratatui sobre crossterm, escribiendo en
// una Salida que acumula.
//
type Terminal = ratatui::Terminal<CrosstermBackend<Salida>>;

//
// Salida a la consola que guarda lo que se le escribe y
// solo lo manda al llamar a enviar. Su flush no hace nada:
// ratatui lo llama tras cada orden y eso partiría el
// dibujo en varios envíos. Las copias (clone) comparten lo
// pendiente: una la usa ratatui y otra el bucle.
//
#[derive(Default, Clone)]
struct Salida {
    pendiente: Rc<RefCell<Vec<u8>>>,
}

impl Salida {
    fn enviar(&mut self) -> std::io::Result<()> {
        let mut stdout = std::io::stdout().lock();
        let mut pendiente = self.pendiente.borrow_mut();
        stdout.write_all(&pendiente)?;
        stdout.flush()?;
        pendiente.clear();
        Ok(())
    }
}

impl Write for Salida {
    fn write(&mut self, datos: &[u8]) -> std::io::Result<usize> {
        self.pendiente.borrow_mut().extend_from_slice(datos);
        Ok(datos.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn ejecutar(
    terminal: &mut Terminal,
    mut salida: Salida,
    app: &mut App,
) -> Result<(), Box<dyn std::error::Error>> {

    //
    // Forma del cursor puesta en el terminal (None: la
    // suya); solo se cambia cuando cambia el modo.
    //
    let mut forma_cursor: Option<bool> = None;

    loop {

        //
        // Todo el dibujo (cambios de pantalla, ocultar,
        // mostrar y colocar el cursor, su forma) se acumula
        // y se envía a la consola en un solo bloque. Si no,
        // la consola de Windows enseña el cursor entre una
        // orden y otra: al escribir en mitad de un campo se
        // le ve saltar al final del texto y volver, porque
        // ratatui lo muestra antes de moverlo a su sitio.
        // Además, el bloque va entre las marcas de
        // "actualización sincronizada", con las que los
        // terminales que las conocen no pintan nada hasta el
        // final (los demás las ignoran).
        //
        queue!(salida, BeginSynchronizedUpdate)?;

        terminal.hide_cursor()?;

        terminal.draw(|frame| {
            ui::draw(frame, app);
        })?;

        if forma_cursor != Some(app.sobrescribir) {
            let forma = if app.sobrescribir {
                SetCursorStyle::BlinkingBar
            } else {
                SetCursorStyle::BlinkingBlock
            };

            queue!(salida, forma)?;
            forma_cursor = Some(app.sobrescribir);
        }

        queue!(salida, EndSynchronizedUpdate)?;

        salida.enviar()?;

        //
        // Del ratón solo interesan el clic izquierdo y la
        // rueda; el resto (moverlo, arrastrar, soltar) se
        // descarta sin volver a dibujar.
        //
        let evento = loop {
            let evento = event::read()?;

            let descartar = matches!(
                &evento,
                Event::Mouse(raton) if !matches!(
                    raton.kind,
                    MouseEventKind::Down(MouseButton::Left)
                        | MouseEventKind::ScrollUp
                        | MouseEventKind::ScrollDown
                )
            );

            if !descartar {
                break evento;
            }
        };

        if let Event::Mouse(raton) = evento {
            match raton.kind {
                MouseEventKind::Down(MouseButton::Left) => app.clic(raton.column, raton.row),
                MouseEventKind::ScrollUp => app.rueda(false),
                MouseEventKind::ScrollDown => app.rueda(true),
                _ => {}
            }

            continue;
        }

        if let Event::Key(key) = evento
        {
            if key.kind != KeyEventKind::Press {
                continue;
            }

            //
            // El mensaje de la línea inferior se muestra
            // hasta la siguiente pulsación.
            //
            app.mensaje = None;
            app.mensaje_solo = false;

            //
            // AltGr llega en Windows como Ctrl + Alt: con las
            // dos teclas a la vez no es un atajo, sino un
            // carácter (@, #, €, [, ]...) que se escribe.
            //
            let control = key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT);

            //
            // Con la ayuda abierta solo se atiende a Esc,
            // que la cierra; el resto de teclas se ignoran.
            //
            if app.ayuda_visible {

                if key.code == KeyCode::Esc {
                    app.ayuda_visible = false;
                }

                continue;
            }

            //
            // Ventana "Buscar" (F8): un campo; Enter busca y
            // Esc cancela.
            //
            if let Some(buscar) = app.buscar.as_mut() {

                let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                let campo = &mut buscar.texto;

                match key.code {
                    KeyCode::Char('c') if control => app.copiar_campo(false),
                    KeyCode::Char('x') if control => app.copiar_campo(true),
                    KeyCode::Char('v') if control => app.pegar_campo(),
                    KeyCode::Char('z') if control => app.deshacer(),

                    KeyCode::Esc => app.cerrar_buscar(),
                    KeyCode::Enter => app.confirmar_buscar(),

                    KeyCode::Left => {
                        campo.preparar_movimiento(shift);
                        campo.izquierda();
                    }
                    KeyCode::Right => {
                        campo.preparar_movimiento(shift);
                        campo.derecha();
                    }
                    KeyCode::Home => {
                        campo.preparar_movimiento(shift);
                        campo.inicio();
                    }
                    KeyCode::End => {
                        campo.preparar_movimiento(shift);
                        campo.fin();
                    }

                    KeyCode::Backspace => campo.borrar_atras(),
                    KeyCode::Delete => campo.suprimir(),

                    KeyCode::Insert => app.sobrescribir = !app.sobrescribir,

                    KeyCode::Char(c) if !control => campo.insertar(c, app.sobrescribir),

                    _ => {}
                }

                continue;
            }

            //
            // Resultados de la búsqueda: Tab cambia entre la
            // lista y la nota, las teclas de movimiento
            // recorren la que tiene el foco, Enter va a la
            // nota, F8 busca de nuevo y Esc vuelve.
            //
            if app.resultados.is_some() {

                match key.code {
                    KeyCode::Esc => app.cerrar_resultados(),
                    KeyCode::Enter => app.ir_a_resultado(),
                    _ if teclas::BUSCAR.pulsada(&key) => app.abrir_buscar(),

                    KeyCode::Tab | KeyCode::BackTab => app.cambiar_panel_resultados(),

                    KeyCode::Up => app.mover_resultados(|actual, _, _| actual.saturating_sub(1)),
                    KeyCode::Down => app.mover_resultados(|actual, _, _| actual.saturating_add(1)),
                    KeyCode::Home => app.mover_resultados(|_, _, _| 0),
                    KeyCode::End => app.mover_resultados(|_, _, maximo| maximo),
                    KeyCode::PageUp => app.mover_resultados(|actual, filas, _| actual.saturating_sub(filas)),
                    KeyCode::PageDown => app.mover_resultados(|actual, filas, _| actual.saturating_add(filas)),

                    _ => {}
                }

                continue;
            }

            //
            // Aviso "no es una base de datos de SAN": Enter
            // o Esc lo cierran.
            //
            if app.aviso_bd.is_some() {

                if matches!(key.code, KeyCode::Enter | KeyCode::Esc) {
                    app.cerrar_aviso_bd();
                }

                continue;
            }

            //
            // Aviso de datos huérfanos: Enter o Esc lo
            // cierran.
            //
            if app.aviso_huerfanas.is_some() {

                if matches!(key.code, KeyCode::Enter | KeyCode::Esc) {
                    app.cerrar_aviso_huerfanas();
                }

                continue;
            }

            //
            // Panel "Nueva nota" (Ins en Notas): Tab cambia
            // entre el título y el texto; Esc lo cierra (de
            // momento no se guarda).
            //
            if let Some(nota) = app.nueva_nota.as_mut() {

                //
                // Con cualquier tecla, el texto vuelve a seguir
                // al cursor (la rueda del ratón lo deja quieto).
                //
                nota.texto.seguir_cursor = true;

                //
                // Panel "¿Descartar los cambios?": SÍ / NO.
                // Esc vuelve a la nota.
                //
                if nota.descartar.is_some() {

                    match key.code {

                        KeyCode::Esc => app.volver_a_nota(),
                        KeyCode::Enter => app.confirmar_descartar(),

                        KeyCode::Tab
                        | KeyCode::BackTab
                        | KeyCode::Left
                        | KeyCode::Right => nota.cambiar_boton_descartar(),

                        _ => {}
                    }

                    continue;
                }

                //
                // Shift con las teclas de movimiento
                // selecciona texto de la nota.
                //
                let shift = key.modifiers.contains(KeyModifiers::SHIFT);

                match key.code {
                    _ if teclas::GUARDAR_NOTA.pulsada(&key) => {
                        app.guardar_nueva_nota();
                        continue;
                    }

                    KeyCode::Char('c') if control => {
                        app.copiar_nota(false);
                        continue;
                    }

                    KeyCode::Char('x') if control => {
                        app.copiar_nota(true);
                        continue;
                    }

                    KeyCode::Char('v') if control => {
                        app.pegar_nota();
                        continue;
                    }

                    KeyCode::Char('z') if control => {
                        app.deshacer();
                        continue;
                    }

                    _ => {}
                }

                let Some(nota) = app.nueva_nota.as_mut() else {
                    continue;
                };

                match key.code {

                    KeyCode::Esc => app.cancelar_nueva_nota(),

                    KeyCode::Tab
                    | KeyCode::BackTab => nota.cambiar_campo(),

                    KeyCode::Enter => nota.enter(),

                    KeyCode::Up => nota.arriba(shift),
                    KeyCode::Down => nota.abajo(shift),
                    KeyCode::Left => nota.izquierda(shift),
                    KeyCode::Right => nota.derecha(shift),
                    KeyCode::Home => nota.inicio(shift, control),
                    KeyCode::End => nota.fin(shift, control),
                    KeyCode::PageUp => nota.pagina_arriba(shift),
                    KeyCode::PageDown => nota.pagina_abajo(shift),

                    KeyCode::Backspace => nota.borrar_atras(),
                    KeyCode::Delete => nota.suprimir(),

                    KeyCode::Insert => app.sobrescribir = !app.sobrescribir,

                    KeyCode::Char(c) if !control => nota.tecla_caracter(c, app.sobrescribir),

                    _ => {}
                }

                continue;
            }

            //
            // Panel "Editar título" (Ctrl + r en Notas):
            // sin botones; Enter guarda y Esc cancela.
            //
            if let Some(dialogo) = app.editar_titulo.as_mut() {

                let shift = key.modifiers.contains(KeyModifiers::SHIFT);

                match key.code {

                    //
                    // Portapapeles en el campo con el foco.
                    //
                    KeyCode::Char('c') if control => app.copiar_campo(false),
                    KeyCode::Char('x') if control => app.copiar_campo(true),
                    KeyCode::Char('v') if control => app.pegar_campo(),
                    KeyCode::Char('z') if control => app.deshacer(),

                    KeyCode::Esc => app.cerrar_editar_titulo(),
                    KeyCode::Enter => app.guardar_editar_titulo(),

                    KeyCode::Left => dialogo.izquierda(shift),
                    KeyCode::Right => dialogo.derecha(shift),
                    KeyCode::Home => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.inicio();
                    }),
                    KeyCode::End => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.fin();
                    }),

                    KeyCode::Backspace => dialogo.editar(|c| c.borrar_atras()),
                    KeyCode::Delete => dialogo.editar(|c| c.suprimir()),

                    KeyCode::Insert => app.sobrescribir = !app.sobrescribir,

                    KeyCode::Char(c) if !control => {
                        let sobrescribir = app.sobrescribir;
                        dialogo.editar(|campo| campo.insertar(c, sobrescribir));
                    }

                    _ => {}
                }

                continue;
            }

            //
            // Panel "Destino" (trasladar rama).
            //
            if let Some(dialogo) = app.trasladar_rama.as_mut() {

                match key.code {

                    KeyCode::Esc => app.cerrar_trasladar_rama(),
                    KeyCode::Enter => app.confirmar_trasladar_rama(),

                    KeyCode::Up => dialogo.arriba(),
                    KeyCode::Down => dialogo.abajo(),
                    KeyCode::Home => dialogo.inicio(),
                    KeyCode::End => dialogo.fin(),
                    KeyCode::PageUp => dialogo.pagina_arriba(),
                    KeyCode::PageDown => dialogo.pagina_abajo(),

                    _ => {}
                }

                continue;
            }

            //
            // Mover nota (Ctrl + t en Notas): solo se
            // atiende a estas teclas; el resto se ignoran
            // (no se abre ningún panel ni ventana).
            //
            if let Some(mover) = app.mover_nota.as_mut() {

                let destinos = &mut mover.destinos;

                match key.code {

                    KeyCode::Esc => app.cerrar_mover_nota(),
                    KeyCode::Enter => app.confirmar_mover_nota(),

                    KeyCode::Up => destinos.arriba(),
                    KeyCode::Down => destinos.abajo(),
                    KeyCode::Home => destinos.inicio(),
                    KeyCode::End => destinos.fin(),
                    KeyCode::PageUp => destinos.pagina_arriba(),
                    KeyCode::PageDown => destinos.pagina_abajo(),

                    _ => {}
                }

                continue;
            }

            //
            // Selector de base de datos.
            //
            if let Some(selector) = app.selector_bd.as_mut() {

                match key.code {

                    KeyCode::Esc => app.cerrar_selector_bd(),
                    KeyCode::Enter => match selector.uso {
                        UsoSelector::AbrirBd => app.abrir_bd_seleccionada(),
                        UsoSelector::ImportarAjustes => app.importar_ajustes(),
                        UsoSelector::ImportarRama(id_destino) => app.importar_rama(id_destino),
                    },

                    KeyCode::Up => selector.mover(-1),
                    KeyCode::Down => selector.mover(1),
                    KeyCode::Home => selector.inicio(),
                    KeyCode::End => selector.fin(),
                    KeyCode::PageUp => selector.pagina_arriba(),
                    KeyCode::PageDown => selector.pagina_abajo(),

                    _ => {}
                }

                continue;
            }

            //
            // Panel "Ajustes / Preferencias".
            //
            if let Some(ajustes) = app.ajustes.as_mut() {

                //
                // Con cualquier tecla, las filas vuelven a
                // seguir al campo activo (la rueda del ratón
                // las deja quietas).
                //
                ajustes.seguir_activo = true;

                let shift = key.modifiers.contains(KeyModifiers::SHIFT);

                //
                // Panel "Exportar ajustes": el nombre del
                // fichero; Enter exporta y Esc vuelve.
                //
                if let Some(dialogo) = ajustes.exportar.as_mut() {
                    match key.code {
                        KeyCode::Char('c') if control => app.copiar_campo(false),
                        KeyCode::Char('x') if control => app.copiar_campo(true),
                        KeyCode::Char('v') if control => app.pegar_campo(),
                        KeyCode::Char('z') if control => app.deshacer(),

                        KeyCode::Esc => app.cerrar_exportar_ajustes(),
                        KeyCode::Enter => app.exportar_ajustes(),

                        KeyCode::Left => dialogo.editar(|c| {
                            c.preparar_movimiento(shift);
                            c.izquierda();
                        }),
                        KeyCode::Right => dialogo.editar(|c| {
                            c.preparar_movimiento(shift);
                            c.derecha();
                        }),
                        KeyCode::Home => dialogo.editar(|c| {
                            c.preparar_movimiento(shift);
                            c.inicio();
                        }),
                        KeyCode::End => dialogo.editar(|c| {
                            c.preparar_movimiento(shift);
                            c.fin();
                        }),

                        KeyCode::Backspace => dialogo.editar(|c| c.borrar_atras()),
                        KeyCode::Delete => dialogo.editar(|c| c.suprimir()),

                        KeyCode::Insert => app.sobrescribir = !app.sobrescribir,

                        KeyCode::Char(c) if !control => dialogo.escribir(c, app.sobrescribir),

                        _ => {}
                    }

                    continue;
                }

                //
                // Selector de colores: flechas para elegir,
                // Enter para ponerlo en el campo y Esc para
                // volver sin cambiarlo.
                //
                if ajustes.selector_color.is_some() {
                    match key.code {
                        KeyCode::Esc => ajustes.cerrar_selector_color(),
                        KeyCode::Enter => ajustes.elegir_color(),
                        KeyCode::Left => ajustes.mover_selector_color(-1, 0),
                        KeyCode::Right => ajustes.mover_selector_color(1, 0),
                        KeyCode::Up => ajustes.mover_selector_color(0, -1),
                        KeyCode::Down => ajustes.mover_selector_color(0, 1),
                        _ => {}
                    }

                    continue;
                }

                match key.code {

                    KeyCode::Char('c') if control => app.copiar_campo(false),
                    KeyCode::Char('x') if control => app.copiar_campo(true),
                    KeyCode::Char('v') if control => app.pegar_campo(),
                    KeyCode::Char('z') if control => app.deshacer(),

                    _ if teclas::APLICAR_AJUSTES.pulsada(&key) => app.guardar_ajustes(),

                    KeyCode::Esc => app.cerrar_ajustes(),
                    //
                    // Enter: en los botones, su acción; en los
                    // colores abre el selector; en los demás
                    // campos pasa al siguiente.
                    //
                    KeyCode::Enter => {
                        if let Some(boton) = ajustes.boton_activo() {
                            match boton {
                                BotonAjustes::Exportar => app.abrir_exportar_ajustes(),
                                BotonAjustes::Importar => app.abrir_importar_ajustes(),
                            }
                        } else if ajustes.campo_es_color() {
                            ajustes.abrir_selector_color();
                        } else {
                            app.cambiar_campo_ajustes(true);
                        }
                    }

                    //
                    // Solo Tab cambia de campo (no ↑ ↓).
                    //
                    KeyCode::Tab => app.cambiar_campo_ajustes(true),
                    KeyCode::BackTab => app.cambiar_campo_ajustes(false),

                    //
                    // En los botones, ← → pasan de uno a otro en
                    // bucle; en los campos, mueven el cursor.
                    //
                    KeyCode::Left if ajustes.boton_activo().is_some() => ajustes.mover_boton(false),
                    KeyCode::Right if ajustes.boton_activo().is_some() => ajustes.mover_boton(true),

                    KeyCode::Left => ajustes.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.izquierda();
                    }),
                    KeyCode::Right => ajustes.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.derecha();
                    }),
                    KeyCode::Home => ajustes.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.inicio();
                    }),
                    KeyCode::End => ajustes.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.fin();
                    }),

                    KeyCode::Backspace => ajustes.editar(|c| c.borrar_atras()),
                    KeyCode::Delete => ajustes.editar(|c| c.suprimir()),

                    KeyCode::Insert => app.sobrescribir = !app.sobrescribir,

                    KeyCode::Char(c) if !control => ajustes.escribir(c, app.sobrescribir),

                    _ => {}
                }

                continue;
            }

            //
            // Panel "Exportar rama" (Ctrl + e en
            // Estructura): el nombre del fichero; Enter
            // exporta y Esc vuelve.
            //
            if let Some(dialogo) = app.exportar_rama.as_mut() {

                let shift = key.modifiers.contains(KeyModifiers::SHIFT);

                match key.code {
                    KeyCode::Char('c') if control => app.copiar_campo(false),
                    KeyCode::Char('x') if control => app.copiar_campo(true),
                    KeyCode::Char('v') if control => app.pegar_campo(),
                    KeyCode::Char('z') if control => app.deshacer(),

                    KeyCode::Esc => app.cerrar_exportar_rama(),
                    KeyCode::Enter => app.exportar_rama(),

                    KeyCode::Left => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.izquierda();
                    }),
                    KeyCode::Right => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.derecha();
                    }),
                    KeyCode::Home => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.inicio();
                    }),
                    KeyCode::End => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.fin();
                    }),

                    KeyCode::Backspace => dialogo.editar(|c| c.borrar_atras()),
                    KeyCode::Delete => dialogo.editar(|c| c.suprimir()),

                    KeyCode::Insert => app.sobrescribir = !app.sobrescribir,

                    KeyCode::Char(c) if !control => dialogo.escribir(c, app.sobrescribir),

                    _ => {}
                }

                continue;
            }

            //
            // Ventana "Nueva base de datos".
            //
            if let Some(dialogo) = app.formulario_bd.as_mut() {

                let shift = key.modifiers.contains(KeyModifiers::SHIFT);

                match key.code {

                    //
                    // Portapapeles en el campo con el foco.
                    //
                    KeyCode::Char('c') if control => app.copiar_campo(false),
                    KeyCode::Char('x') if control => app.copiar_campo(true),
                    KeyCode::Char('v') if control => app.pegar_campo(),
                    KeyCode::Char('z') if control => app.deshacer(),

                    KeyCode::Esc => app.cerrar_formulario_bd(),
                    KeyCode::Enter => app.aceptar_formulario_bd(),

                    //
                    // Solo Tab cambia de campo (no ↑ ↓).
                    //
                    KeyCode::Tab => dialogo.siguiente(),
                    KeyCode::BackTab => dialogo.anterior(),

                    KeyCode::Left => dialogo.izquierda(shift),
                    KeyCode::Right => dialogo.derecha(shift),
                    KeyCode::Home => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.inicio();
                    }),
                    KeyCode::End => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.fin();
                    }),

                    KeyCode::Backspace => dialogo.editar(|c| c.borrar_atras()),
                    KeyCode::Delete => dialogo.editar(|c| c.suprimir()),

                    KeyCode::Insert => app.sobrescribir = !app.sobrescribir,

                    KeyCode::Char(c) if !control => dialogo.escribir(c, app.sobrescribir),

                    _ => {}
                }

                continue;
            }

            //
            // Con la ventana "Eliminar rama" abierta solo se
            // atiende a sus teclas.
            //
            //
            // Ventana "Eliminar nota".
            //
            if let Some(dialogo) = app.eliminar_nota.as_mut() {

                match key.code {

                    KeyCode::Esc => app.cerrar_eliminar_nota(),
                    KeyCode::Enter => app.confirmar_eliminar_nota(),

                    KeyCode::Tab
                    | KeyCode::BackTab
                    | KeyCode::Left
                    | KeyCode::Right => dialogo.cambiar_boton(),

                    _ => {}
                }

                continue;
            }

            if let Some(dialogo) = app.eliminar_rama.as_mut() {

                match key.code {

                    KeyCode::Esc => app.cerrar_eliminar_rama(),
                    KeyCode::Enter => app.confirmar_eliminar_rama(),

                    KeyCode::Tab
                    | KeyCode::BackTab
                    | KeyCode::Left
                    | KeyCode::Right => dialogo.cambiar_boton(),

                    _ => {}
                }

                continue;
            }

            //
            // Con la ventana "Nueva rama" o "Editar rama"
            // abierta las teclas
            // van a ella; el resto se ignoran.
            //
            if let Some(dialogo) = app.formulario_rama.as_mut() {

                let shift = key.modifiers.contains(KeyModifiers::SHIFT);

                match key.code {

                    //
                    // Portapapeles en el campo con el foco.
                    //
                    KeyCode::Char('c') if control => app.copiar_campo(false),
                    KeyCode::Char('x') if control => app.copiar_campo(true),
                    KeyCode::Char('v') if control => app.pegar_campo(),
                    KeyCode::Char('z') if control => app.deshacer(),

                    KeyCode::Esc => app.cerrar_formulario_rama(),
                    KeyCode::Enter => app.aceptar_formulario_rama(),

                    //
                    // Solo Tab cambia de campo (no ↑ ↓).
                    //
                    KeyCode::Tab => dialogo.siguiente(),
                    KeyCode::BackTab => dialogo.anterior(),

                    KeyCode::Left => dialogo.izquierda(shift),
                    KeyCode::Right => dialogo.derecha(shift),
                    KeyCode::Home => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.inicio();
                    }),
                    KeyCode::End => dialogo.editar(|c| {
                        c.preparar_movimiento(shift);
                        c.fin();
                    }),

                    KeyCode::Backspace => dialogo.editar(|c| c.borrar_atras()),
                    KeyCode::Delete => dialogo.editar(|c| c.suprimir()),

                    KeyCode::Insert => app.sobrescribir = !app.sobrescribir,

                    KeyCode::Char(c) if !control => dialogo.escribir(c, app.sobrescribir),

                    _ => {}
                }

                continue;
            }

            //
            // Marcando varias notas: espacio marca o
            // desmarca, las teclas de cursor se mueven, Esc
            // cancela y Enter confirma; el resto se ignora.
            //
            if app.marcar_notas.is_some() {

                let shift = key.modifiers.contains(KeyModifiers::SHIFT);

                match key.code {
                    //
                    // Shift + Inicio / Fin / ↑ / ↓ invierten la
                    // marca de un tramo; Shift + t, d o Del eligen la
                    // acción si se entró sin ella.
                    //
                    KeyCode::Home if shift => app.marcar_hasta_inicio(),
                    KeyCode::End if shift => app.marcar_hasta_fin(),
                    KeyCode::Up if shift => app.marcar_arriba(),
                    KeyCode::Down if shift => app.marcar_abajo(),
                    _ if teclas::TRASLADAR_VARIAS.pulsada(&key) && sin_accion(app) => {
                        app.accion_marcadas(AccionMarcar::Trasladar)
                    }
                    _ if teclas::DUPLICAR_VARIAS.pulsada(&key) && sin_accion(app) => {
                        app.accion_marcadas(AccionMarcar::Duplicar)
                    }
                    KeyCode::Delete if shift && sin_accion(app) => {
                        app.accion_marcadas(AccionMarcar::Borrar)
                    }

                    KeyCode::Esc => app.cancelar_marcar_notas(),
                    KeyCode::Enter => app.confirmar_marcar_notas(),
                    KeyCode::Char(' ') => app.alternar_marca_nota(),
                    KeyCode::Up => app.mover_arriba(),
                    KeyCode::Down => app.mover_abajo(),
                    KeyCode::Home => app.mover_inicio(),
                    KeyCode::End => app.mover_fin(),
                    KeyCode::PageUp => app.pagina_arriba(),
                    KeyCode::PageDown => app.pagina_abajo(),
                    _ => {}
                }

                continue;
            }

            match key.code {

                _ if teclas::SALIR.pulsada(&key) => break,

                _ if teclas::AYUDA.pulsada(&key) => {
                    app.ayuda_visible = true;
                }

                _ if teclas::NUEVA_BD.pulsada(&key) => app.abrir_nueva_bd(),

                _ if teclas::OTRA_BD.pulsada(&key) => app.abrir_otra_bd(),

                _ if teclas::AJUSTES.pulsada(&key) => app.abrir_preferencias(),

                //
                // Ctrl + e (teclas::EXPORTAR_RAMA) en Estructura: exportar la rama
                // seleccionada a un fichero .san.json.
                //
                _ if teclas::EXPORTAR_RAMA.pulsada(&key) && app.panel_activo == PanelActivo::Estructura => {
                    app.abrir_exportar_rama();
                }

                //
                // Ctrl + l (teclas::IMPORTAR_RAMA) en Estructura: importar un fichero
                // .san.json dentro de la rama seleccionada.
                //
                _ if teclas::IMPORTAR_RAMA.pulsada(&key) && app.panel_activo == PanelActivo::Estructura => {
                    app.abrir_importar_rama();
                }

                //
                // F8 (teclas::BUSCAR): buscar notas por su título.
                //
                _ if teclas::BUSCAR.pulsada(&key) => app.abrir_buscar(),

                KeyCode::Tab => {

                    if key.modifiers.contains(
                        KeyModifiers::SHIFT
                    ) {
                        app.panel_anterior();
                    } else {
                        app.siguiente_panel();
                    }
                }

                KeyCode::BackTab => {
                    app.panel_anterior();
                }

                //
                // → en Estructura: lo mismo que el Tabulador,
                // pasa al panel Notas (por comodidad del
                // usuario, que la pulsa a veces para eso).
                //
                KeyCode::Right if app.panel_activo == PanelActivo::Estructura => {
                    app.siguiente_panel();
                }

                //
                // Vista de la Nota en solo lectura: las
                // teclas de movimiento mueven el cursor (con
                // Shift, seleccionan) y Ctrl + c copia la
                // selección. Lo demás que escribiría se
                // ignora (no hay arms para ello aquí).
                //
                KeyCode::Char('c') if control && app.panel_activo == PanelActivo::VistaNota => {
                    app.copiar_vista();
                }

                KeyCode::Up
                | KeyCode::Down
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown
                    if app.panel_activo == PanelActivo::VistaNota =>
                {
                    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

                    //
                    // ↑ al comienzo de la nota sube al panel
                    // Notas.
                    //
                    if key.code == KeyCode::Up && !shift && app.subir_desde_vista() {
                        continue;
                    }

                    app.mover_vista(shift, |area| {
                        let pagina = area.alto.max(1) as isize;

                        match key.code {
                            KeyCode::Up => area.mover_filas(-1),
                            KeyCode::Down => area.mover_filas(1),
                            KeyCode::Left => area.izquierda(),
                            KeyCode::Right => area.derecha(),
                            KeyCode::Home if control => area.inicio_texto(),
                            KeyCode::End if control => area.fin_texto(),
                            KeyCode::Home => area.inicio(),
                            KeyCode::End => area.fin(),
                            KeyCode::PageUp => area.mover_filas(-pagina),
                            KeyCode::PageDown => area.mover_filas(pagina),
                            _ => {}
                        }
                    });
                }

                //
                // ← en Notas: lo mismo que Shift + Tabulador,
                // vuelve al panel Estructura.
                //
                KeyCode::Left if app.panel_activo == PanelActivo::Notas => {
                    app.panel_anterior();
                }

                //
                // Shift + Inicio / Fin / ↑ / ↓ en Notas:
                // invertir la marca de un tramo de notas
                // (selector sin acción).
                //
                KeyCode::Home
                    if key.modifiers.contains(KeyModifiers::SHIFT)
                        && app.panel_activo == PanelActivo::Notas =>
                {
                    app.marcar_hasta_inicio();
                }

                KeyCode::End
                    if key.modifiers.contains(KeyModifiers::SHIFT)
                        && app.panel_activo == PanelActivo::Notas =>
                {
                    app.marcar_hasta_fin();
                }

                KeyCode::Up
                    if key.modifiers.contains(KeyModifiers::SHIFT)
                        && app.panel_activo == PanelActivo::Notas =>
                {
                    app.marcar_arriba();
                }

                KeyCode::Down
                    if key.modifiers.contains(KeyModifiers::SHIFT)
                        && app.panel_activo == PanelActivo::Notas =>
                {
                    app.marcar_abajo();
                }

                KeyCode::Up => app.mover_arriba(),
                KeyCode::Down => app.mover_abajo(),
                KeyCode::Home => app.mover_inicio(),
                KeyCode::End => app.mover_fin(),
                KeyCode::PageUp => app.pagina_arriba(),
                KeyCode::PageDown => app.pagina_abajo(),

                KeyCode::Enter => app.pulsar_enter(),

                KeyCode::Char('+') => app.expandir_rama(),
                KeyCode::Char('-') => app.contraer_rama(),
                //
                // En Notas, la barra espaciadora entra en
                // la multiselección (selector sin acción).
                //
                KeyCode::Char(' ') if app.panel_activo == PanelActivo::Notas => {
                    app.entrar_multiseleccion();
                }

                KeyCode::Char(' ') => app.alternar_rama(),

                //
                // En Estructura añade una rama; en Notas
                // una nota.
                //
                KeyCode::Insert => {
                    if app.panel_activo == PanelActivo::Notas {
                        app.abrir_nueva_nota();
                    } else {
                        app.abrir_nueva_rama();
                    }
                }

                //
                // En Estructura edita la rama; en Notas, el
                // título de la nota.
                //
                _ if teclas::EDITAR.pulsada(&key) => {
                    if app.panel_activo == PanelActivo::Notas {
                        app.abrir_editar_titulo();
                    } else {
                        app.abrir_editar_rama();
                    }
                }

                //
                // En Estructura traslada la rama y en Notas
                // mueve la nota. En "Vista de la Nota" no hace
                // nada (desde el 18.12.2026).
                //
                _ if teclas::TRASLADAR.pulsada(&key) => match app.panel_activo {
                    PanelActivo::Notas => app.abrir_mover_nota(),
                    PanelActivo::Estructura => app.abrir_trasladar_rama(),
                    PanelActivo::VistaNota => {}
                },

                //
                // En Estructura duplica la rama y en Notas la
                // nota. En "Vista de la Nota" no hace nada
                // (desde el 18.12.2026).
                //
                _ if teclas::DUPLICAR.pulsada(&key) => match app.panel_activo {
                    PanelActivo::Notas => app.duplicar_nota(),
                    PanelActivo::Estructura => app.abrir_duplicar_rama(),
                    PanelActivo::VistaNota => {}
                },

                //
                // Shift + t (teclas::TRASLADAR_VARIAS) en Notas:
                // marcar varias notas para trasladarlas.
                //
                _ if teclas::TRASLADAR_VARIAS.pulsada(&key)
                    && app.panel_activo == PanelActivo::Notas =>
                {
                    app.abrir_marcar_notas(AccionMarcar::Trasladar);
                }

                //
                // Shift + d (teclas::DUPLICAR_VARIAS) en Notas:
                // marcar varias notas para duplicarlas.
                //
                _ if teclas::DUPLICAR_VARIAS.pulsada(&key)
                    && app.panel_activo == PanelActivo::Notas =>
                {
                    app.abrir_marcar_notas(AccionMarcar::Duplicar);
                }

                //
                // Shift + Del en Notas: marcar varias notas
                // para borrar.
                //
                KeyCode::Delete
                    if key.modifiers.contains(KeyModifiers::SHIFT)
                        && app.panel_activo == PanelActivo::Notas =>
                {
                    app.abrir_marcar_notas(AccionMarcar::Borrar);
                }

                //
                // En "Vista de la Nota" Del no hace nada
                // (desde el 18.12.2026): la nota se borra
                // desde el panel Notas.
                //
                KeyCode::Delete => match app.panel_activo {
                    PanelActivo::Notas => app.abrir_eliminar_nota(),
                    PanelActivo::Estructura => app.abrir_eliminar_rama(),
                    PanelActivo::VistaNota => {}
                },

                _ => {}
            }
        }
    }

    Ok(())
}

//
// Selector de notas abierto con Shift + Inicio / Fin /
// ↑ / ↓, sin acción elegida todavía.
//
fn sin_accion(app: &App) -> bool {
    app.marcar_notas.as_ref().is_some_and(|m| m.accion.is_none())
}
