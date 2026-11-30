mod app;
mod config;
mod database;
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
// valor. Todos van siempre solos:
//
//   san --help             muestra la ayuda y termina.
//   san --ayuda            igual que --help.
//   san .                  san usa como carpeta la carpeta
//                          en curso.
//   san --rutadb=<ruta>    san usa como carpeta <ruta>, que
//                          debe ser completa y existir.
//   san --ficherodb=<ruta> san abre el fichero <ruta>, que
//                          debe ser completa y existir, y
//                          usa como carpeta la del fichero.
//   san --arboldb=<ruta>   dibuja en la terminal el árbol de
//                          ramas del fichero <ruta>, todo
//                          expandido, y termina. <ruta> puede
//                          ser completa o solo el nombre de
//                          un fichero de la carpeta en curso.
//
// Más de un parámetro muestra VARIOS_PARAMETROS y cualquier
// otra cosa PARAMETROS_INCORRECTOS, en ambos casos con una línea en blanco (\r\n)
// antes y después, y termina con error (1), sin abrir la
// pantalla.
// ======================================================

const PARAMETROS_INCORRECTOS: &str = "Error.\r\n\
Parámetro no reconocido.\r\n\
Use <san --help> o <san --ayuda> para ver su uso.";

//
// Mensaje para cuando llega más de un parámetro (una fila
// por línea).
//
const VARIOS_PARAMETROS: &str = "Error.\r\n\
Puedes usar san solo o con un único parámetro.\r\n\
Use <san --help> o <san --ayuda> para ver su uso.";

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
// (absoluta) y un fichero que exista (con cualquier
// extensión). Si no, termina con error. La carpeta del
// fichero pasa a ser la de san y el fichero se abre al
// arrancar.
//
fn fijar_ficherodb(valor: &str) {
    let ruta = std::path::PathBuf::from(valor);

    if !ruta.is_absolute() {
        salir_con_error(&format!("La ruta '{}' no es una ruta completa.", valor));
    }

    if !ruta.is_file() {
        salir_con_error(&format!("El fichero '{}' no existe.", valor));
    }

    if let Some(carpeta) = ruta.parent() {
        config::fijar_ruta_san(carpeta.to_path_buf());
    }

    config::fijar_fichero_inicial(ruta);
}

//
// "--arboldb": la ruta puede ser completa o solo el nombre
// de un fichero (sin carpetas), que se busca en la carpeta
// en curso. Comprueba que el fichero exista y sea de SAN; dibuja el árbol con todas las
// ramas expandidas y termina, sin abrir la pantalla. Con
// una línea en blanco antes y después, como la ayuda.
//
fn dibujar_arboldb(valor: &str) -> ! {
    let mut ruta = std::path::PathBuf::from(valor);

    if !ruta.is_absolute() {
        //
        // Solo el nombre del fichero: un único componente
        // normal (ni carpetas, ni "." o "..").
        //
        let solo_nombre = {
            let mut partes = ruta.components();
            matches!(
                (partes.next(), partes.next()),
                (Some(std::path::Component::Normal(_)), None)
            )
        };

        if !solo_nombre {
            salir_con_error(&format!("La ruta '{}' no es una ruta completa.", valor));
        }

        match std::env::current_dir() {
            Ok(carpeta) => ruta = carpeta.join(&ruta),
            Err(error) => {
                salir_con_error(&format!("No se pudo obtener la carpeta en curso: {}", error));
            }
        }
    }

    if !ruta.is_file() {
        salir_con_error(&format!("El fichero '{}' no existe.", valor));
    }

    if let Err(motivo) = database::validar_bd(&ruta) {
        salir_con_error(&format!(
            "El fichero '{}' no es una base de datos de SAN ({}).",
            valor, motivo
        ));
    }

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

fn leer_parametros() {
    let parametros: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();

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
        "Uso:".to_string(),
        "  san --help       Display this help.".to_string(),
        "  san --ayuda      Muestra esta ayuda.".to_string(),
        format!("  san              Inicia 'san' en su ruta por defecto. '{}'", RUTA_AYUDA),
        "  san .            Inicia 'san' en la ruta en curso.".to_string(),
        "  san --rutadb     Inicia 'san' en la ruta indicada.".to_string(),
        "                   san --rutadb=/ruta_completa/carpeta_elegida/".to_string(),
        "  san --ficherodb  Inicia 'san' abriendo el fichero indicado de la ruta indicada.".to_string(),
        "                   san --ficherodb=/ruta_completa/carpeta_elegida/fichero_elegido.db".to_string(),
        "  san --arboldb    Dibuja en la terminal la estructura de las ramas.".to_string(),
        "                   san --arboldb=/ruta_completa/carpeta_elegida/fichero_elegido.db".to_string(),
        "                   san --arboldb=fichero_elegido.db".to_string(),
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
                    KeyCode::F(8) => app.abrir_buscar(),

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
                    KeyCode::Char('g') if control => {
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

                    KeyCode::Char('a') if control => app.guardar_ajustes(),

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
                    KeyCode::Char('T') if !control && sin_accion(app) => {
                        app.accion_marcadas(AccionMarcar::Trasladar)
                    }
                    KeyCode::Char('D') if !control && sin_accion(app) => {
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

                KeyCode::Char('q') if control => break,

                KeyCode::Char('a') if control => {
                    app.ayuda_visible = true;
                }

                KeyCode::Char('n') if control => app.abrir_nueva_bd(),

                KeyCode::Char('o') if control => app.abrir_otra_bd(),

                KeyCode::Char('p') if control => app.abrir_preferencias(),

                //
                // F8: buscar notas por su título.
                //
                KeyCode::F(8) => app.abrir_buscar(),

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
                KeyCode::Char('r') if control => {
                    if app.panel_activo == PanelActivo::Notas {
                        app.abrir_editar_titulo();
                    } else {
                        app.abrir_editar_rama();
                    }
                }

                //
                // En Estructura traslada la rama; en Notas
                // y en "Vista de la Nota" mueve la nota.
                //
                KeyCode::Char('t') if control => {
                    if app.panel_activo != PanelActivo::Estructura {
                        app.abrir_mover_nota();
                    } else {
                        app.abrir_trasladar_rama();
                    }
                }

                //
                // En Estructura duplica la rama; en Notas y
                // en "Vista de la Nota", la nota.
                //
                KeyCode::Char('d') if control => {
                    if app.panel_activo != PanelActivo::Estructura {
                        app.duplicar_nota();
                    } else {
                        app.abrir_duplicar_rama();
                    }
                }

                //
                // En Estructura elimina la rama; en Notas y
                // en "Vista de la Nota", la nota.
                //
                //
                // Shift + t en Notas: marcar varias notas
                // para trasladarlas.
                //
                KeyCode::Char('T')
                    if !control && app.panel_activo == PanelActivo::Notas =>
                {
                    app.abrir_marcar_notas(AccionMarcar::Trasladar);
                }

                //
                // Shift + d en Notas: marcar varias notas
                // para duplicarlas.
                //
                KeyCode::Char('D')
                    if !control && app.panel_activo == PanelActivo::Notas =>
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

                KeyCode::Delete => {
                    if app.panel_activo != PanelActivo::Estructura {
                        app.abrir_eliminar_nota();
                    } else {
                        app.abrir_eliminar_rama();
                    }
                }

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
