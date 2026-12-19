use std::collections::HashSet;
use std::str::FromStr;

use ratatui::{
    prelude::*,
    widgets::{
        Block,
        BorderType,
        Borders,
        Clear,
        List,
        ListItem,
        Padding,
        Paragraph,
        Scrollbar,
        ScrollbarOrientation,
        ScrollbarState,
    },
};

use unicode_width::{
    UnicodeWidthChar,
    UnicodeWidthStr,
};

use crate::{
    teclas,
    app::{
        AccionMarcar,
        AreaTexto,
        Ajustes,
        AJUSTES_MAX_COLOR,
        BotonAjustes,
        ExportarAjustes,
        ExportarRama,
        UsoSelector,
        COLORES_SELECTOR,
        COLUMNAS_SELECTOR,
        App,
        AvisoBd,
        AvisoHuerfanas,
        Buscar,
        Resultados,
        TituloBd,
        CampoBd,
        CampoRama,
        CampoTexto,
        EditarTitulo,
        EliminarNota,
        EliminarRama,
        FormularioBd,
        FormularioRama,
        CampoNota,
        ModoRama,
        NotaVista,
        NuevaNota,
        partir_en_filas,
        PanelActivo,
        SelectorBd,
        TrasladarRama,
        ZonasPaneles,
    },
    database::{es_color, PARAM_BD_DESCRIPCION},
    tree::{
        normalizar_icono,
        recortar,
        unicode_a_caracter,
    },
    config::{
        obtener_ruta_san,
        AJUSTES_EXTENSION,
        RAMA_EXTENSION,
        ANCHO_BARRA_SCROLL,
        AYUDA_ALTO,
        AYUDA_ANCHO,
        VERSION_SAN,
        BD_EXTENSION,
        ICONO_ELIMINAR_RAMA,
        ICONO_WARNING,
        LINEA_INFERIOR_ALTO,
        LINEA_SUPERIOR_ALTO,
        MIN_SCREEN_HEIGHT,
        MIN_SCREEN_WIDTH,
    },
};

fn draw_terminal_too_small(
    frame: &mut Frame
) {
    let area = frame.area();

    let layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(
            "Tamaño de la terminal insuficiente."
        )
        .alignment(Alignment::Center),
        layout[1],
    );

    frame.render_widget(
        Paragraph::new(
            "Mínimo necesario 100 x 25"
        )
        .alignment(Alignment::Center),
        layout[3],
    );
}

// ======================================================
// Texto de la línea superior en `ancho` columnas. Si no
// cabe se recorta solo la descripción (con "…"); el
// nombre del fichero y la fecha se mantienen. Solo si ni
// siquiera caben ellos se recorta la línea entera.
// ======================================================

fn linea_titulo_bd(
    titulo: &TituloBd,
    ancho: usize,
) -> String {
    let inicio = format!("[{}] - [", titulo.fichero);
    let fin = format!("] - Últ. actualización {}", titulo.actualizacion);

    let fijo = inicio.width() + fin.width();

    //
    // Al menos una columna para la descripción ("…").
    //
    if fijo + 1 > ancho {
        let completa = format!("{}{}{}", inicio, titulo.descripcion, fin);
        return recortar(&completa, ancho);
    }

    format!(
        "{}{}{}",
        inicio,
        recortar(&titulo.descripcion, ancho - fijo),
        fin
    )
}

// Panel con borde doble si está activo y simple si no, y
// con los colores (`estilo`) de su panel.
fn crear_bloque(
    titulo: &str,
    activo: bool,
    estilo: Style,
) -> Block<'static> {

    let borde = if activo {
        BorderType::Double
    } else {
        BorderType::Plain
    };

    Block::default()
        .title(format!(" {} ", titulo))
        .borders(Borders::ALL)
        .border_type(borde)
        .style(estilo)
}

pub fn draw(
    frame: &mut Frame,
    app: &mut App,
) {
    let area = frame.area();

    //
    // Las zonas de los paneles (para el ratón) se vuelven a
    // poner en cada dibujo; las que no se ven quedan vacías.
    //
    app.zonas = ZonasPaneles::default();

    if area.width < MIN_SCREEN_WIDTH
        || area.height < MIN_SCREEN_HEIGHT
    {
        draw_terminal_too_small(frame);
        return;
    }

    //
    // Colores de TB_PREFERENCIAS (App.colores). Primero se
    // pinta toda la pantalla con los del "resto de
    // paneles"; cada panel pinta después los suyos, y las
    // líneas superior e inferior los de LINEAS_SUP_INF.
    //
    let colores = app.colores;
    let estilo_info = colores.informativo.estilo();

    frame.render_widget(Block::new().style(estilo_info), area);

    //
    // Resultados de la búsqueda (F8): ocupan toda la
    // pantalla, también la fila de la base de datos.
    //
    if app.resultados.is_some() {
        draw_resultados(frame, app, area);

        if let Some(buscar) = &app.buscar {
            draw_buscar(frame, colores.edicion_nota.estilo(), app.edicion_notas.ancho, buscar);
        }

        return;
    }

    let layout_principal = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(LINEA_SUPERIOR_ALTO),
            Constraint::Min(1),
            Constraint::Length(LINEA_INFERIOR_ALTO),
        ])
        .split(area);

    let linea_superior = layout_principal[0];
    let area_central = layout_principal[1];
    let linea_inferior = layout_principal[2];

    let estilo_lineas = colores.lineas_sup_inf.estilo();

    frame.render_widget(Block::new().style(estilo_lineas), linea_superior);
    frame.render_widget(Block::new().style(estilo_lineas), linea_inferior);

    //
    // Línea superior: "[notas.db] - [Descripción] - Últ.
    // actualización dd.mm.yyyy hh:mm" centrado; vacía si
    // no hay base de datos abierta.
    //
    if let Some(titulo) = &app.titulo_bd {
        frame.render_widget(
            Paragraph::new(linea_titulo_bd(titulo, linea_superior.width as usize))
                .alignment(Alignment::Center),
            linea_superior,
        );
    }

    //
    // Con el panel "Destino" abierto (trasladar rama),
    // Estructura y Destino ocupan la mitad cada uno.
    //
    let trasladando = app.trasladar_rama.is_some();

    //
    // Porcentajes de TB_PREFERENCIAS de la base de datos
    // abierta (App.proporciones).
    //
    let proporciones = app.proporciones;

    let (ancho_estructura_pct, ancho_derecha_pct) = if trasladando {
        (PANEL_TRASLADAR_ANCHO, 100 - PANEL_TRASLADAR_ANCHO)
    } else {
        (proporciones.estructura_ancho, proporciones.notas_vista_nota_ancho)
    };

    let layout_horizontal = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(ancho_estructura_pct),
            Constraint::Percentage(ancho_derecha_pct),
        ])
        .split(area_central);

    let panel_estructura = layout_horizontal[0];
    let area_derecha = layout_horizontal[1];

    //
    // Entre "Notas" y "Vista de la Nota", una línea con
    // las fechas de la nota seleccionada (se le quita al
    // alto de la vista, que termina a la altura de
    // Estructura).
    //
    let layout_derecha = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(proporciones.notas_alto),
            Constraint::Percentage(proporciones.vista_nota_alto),
        ])
        .split(area_derecha);

    let panel_notas = layout_derecha[0];

    let layout_vista = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(LINEA_FECHAS_ALTO),
            Constraint::Min(1),
        ])
        .split(layout_derecha[1]);

    let linea_fechas = layout_vista[0];
    let panel_vista_nota = layout_vista[1];

    app.zonas.estructura = panel_estructura;
    app.zonas.notas = panel_notas;
    app.zonas.vista_nota = panel_vista_nota;

    //
    // Moviendo una nota (Ctrl + t en Notas), Estructura
    // se ve como panel activo (borde doble) y Notas no.
    //
    let moviendo = app.mover_nota.is_some();

    let estructura_activa =
        (app.panel_activo == PanelActivo::Estructura && !trasladando)
            || moviendo;

    //
    // Mientras se mueve una nota, Estructura hace de panel
    // de destino y se titula "Destino".
    //
    let bloque_estructura = crear_bloque(
        if moviendo { "Destino" } else { "Estructura" },
        estructura_activa,
        colores.estructura.estilo(),
    );

    let interior_estructura = bloque_estructura.inner(panel_estructura);

    //
    // Barra de scroll a la izquierda, dentro del panel y
    // separada de las ramas por un espacio: solo con
    // pantalla de ANCHO_BARRA_SCROLL columnas o más y si
    // las ramas visibles no caben en el panel.
    //
    let filas_estructura = interior_estructura.height as usize;

    app.filas_estructura = filas_estructura;

    //
    // Con ese ancho el hueco de la barra se reserva
    // siempre, haga falta o no, para que las ramas no
    // cambien de sitio.
    //
    let hueco_barra = area.width >= ANCHO_BARRA_SCROLL;

    let total_lineas = match &app.mover_nota {
        Some(mover) => mover.destinos.lineas.len(),
        None => app.visibles.len(),
    };

    let con_barra = hueco_barra
        && total_lineas > filas_estructura;

    let zona_ramas = if hueco_barra {
        Rect {
            x: interior_estructura.x + 2,
            width: interior_estructura.width.saturating_sub(2),
            ..interior_estructura
        }
    } else {
        interior_estructura
    };

    let ancho_estructura = zona_ramas.width as usize;

    //
    // Moviendo una nota: el árbol completo, sin
    // 'Eliminadas' ni su contenido, con la rama de la nota
    // en gris (como en el panel "Destino").
    //
    let items: Vec<ListItem> = match &app.mover_nota {

        Some(mover) => lineas_destino(&app.nodos_arbol, &mover.destinos, ancho_estructura),

        None => app
            .visibles
            .iter()
            .map(|&indice| {
                let nodo = &app.nodos_arbol[indice];
                let con_notas = app.rama_notas == Some(nodo.id_arbol);

                //
                // La rama marcada con ◀ (sus notas están en
                // el panel Notas) va en negrita; el resto,
                // normal.
                //
                let item = ListItem::new(nodo.linea(
                    ancho_estructura,
                    app.contraidas.contains(&nodo.id_arbol),
                    con_notas,
                ));

                if con_notas { item.style(Style::new().bold()) } else { item }
            })
            .collect(),
    };

    //
    // La selección se ve en vídeo inverso con el panel
    // activo; sin él no se distingue (solo la rama
    // marcada, en negrita). Con el panel "Destino"
    // abierto sigue en vídeo inverso, para ver qué rama
    // se está trasladando.
    //
    let estilo_seleccion =
        if estructura_activa || trasladando {
            Style::new().reversed()
        } else {
            Style::new()
        };

    let lista = List::new(items)
        .highlight_style(estilo_seleccion);

    frame.render_widget(bloque_estructura, panel_estructura);

    let estado_lista = match app.mover_nota.as_mut() {
        Some(mover) => {
            mover.destinos.filas = filas_estructura;
            &mut mover.destinos.estado
        }
        None => &mut app.estado_arbol,
    };

    ajustar_desplazamiento_lista(estado_lista, total_lineas, filas_estructura);

    frame.render_stateful_widget(
        lista,
        zona_ramas,
        &mut *estado_lista,
    );

    if con_barra {
        let mut estado_barra = ScrollbarState::new(total_lineas)
            .viewport_content_length(filas_estructura)
            .position(estado_lista.selected().unwrap_or(0));

        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalLeft)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("█")
                .track_style(Style::new().dark_gray())
                .thumb_style(Style::new().dark_gray()),
            interior_estructura,
            &mut estado_barra,
        );
    }

    if trasladando {
        draw_destino(frame, app, area_derecha, hueco_barra);
    } else {
        //
        // Panel Notas: una línea por nota (▶ si es la de la vista y título),
        // con la selección igual que en Estructura.
        //
        //
        // Con "Nueva nota", "Editar nota" o "Editar título"
        // abiertos el panel pierde el foco (borde simple) y
        // lo recupera al cerrarlos.
        //
        let notas_activa = app.panel_activo == PanelActivo::Notas
            && !moviendo
            && app.nueva_nota.is_none()
            && app.editar_titulo.is_none();

        let bloque_notas = crear_bloque(
            "Notas",
            notas_activa,
            colores.notas.estilo(),
        );

        let interior_notas = bloque_notas.inner(panel_notas);

        app.filas_notas = interior_notas.height as usize;

        let ancho_notas = interior_notas.width as usize;

        let id_nota_vista = app.nota_vista.as_ref().map(|nota| nota.id_nota);

        let items_notas: Vec<ListItem> = app
            .notas
            .iter()
            .map(|nota| {
                //
                // Marcando varias notas: sin ▶ y con ✅ y
                // negrita en las marcadas.
                //
                if let Some(marcar) = app.marcar_notas.as_ref() {
                    let marcada = marcar.marcadas.contains(&nota.id_nota);
                    let item = ListItem::new(nota.linea_marcar(ancho_notas, marcada));

                    return if marcada { item.style(Style::new().bold()) } else { item };
                }

                let en_vista = id_nota_vista == Some(nota.id_nota);

                //
                // La nota marcada con ▶ (la de "Vista de la
                // Nota") va en negrita; el resto, normal.
                //
                let item = ListItem::new(nota.linea(ancho_notas, en_vista));

                if en_vista { item.style(Style::new().bold()) } else { item }
            })
            .collect();

        //
        // Selección en vídeo inverso solo con el panel
        // activo; moviendo una nota, también, para ver cuál
        // se mueve.
        //
        let estilo_seleccion_notas =
            if notas_activa || moviendo {
                Style::new().reversed()
            } else {
                Style::new()
            };

        frame.render_widget(bloque_notas, panel_notas);

        ajustar_desplazamiento_lista(
            &mut app.estado_notas,
            app.notas.len(),
            interior_notas.height as usize,
        );

        frame.render_stateful_widget(
            List::new(items_notas)
                .highlight_style(estilo_seleccion_notas),
            interior_notas,
            &mut app.estado_notas,
        );

        //
        // Vista de la Nota: texto de la nota cargada con
        // Enter en Notas (vacío si no hay ninguna).
        //
        let vista_activa = app.panel_activo == PanelActivo::VistaNota
            && !moviendo
            && app.nueva_nota.is_none()
            && app.editar_titulo.is_none();

        let bloque_vista = crear_bloque(
            "Vista de la Nota",
            vista_activa,
            colores.vista_nota.estilo(),
        );

        let interior_vista = bloque_vista.inner(panel_vista_nota);

        frame.render_widget(bloque_vista, panel_vista_nota);

        //
        // El texto se dibuja como en el editor (cursor y
        // selección, en solo lectura); el cursor solo se ve
        // con el panel activo y sin otra ventana encima.
        //
        if let Some(vista) = app.nota_vista.as_mut() {
            //
            // Al perder el foco se quita la selección, para
            // que no se siga viendo.
            //
            if !vista_activa {
                vista.area.ancla = None;
            }

            let zona_texto = Rect {
                x: interior_vista.x + 2,
                width: interior_vista.width.saturating_sub(2),
                ..interior_vista
            };

            if zona_texto.width > 0 && zona_texto.height > 0 {
                let cursor = dibujar_area_texto(
                    frame,
                    &mut vista.area,
                    zona_texto,
                    interior_vista,
                    colores.vista_nota.estilo(),
                );

                let sin_ventanas = !app.ayuda_visible
                    && app.buscar.is_none()
                    && app.resultados.is_none()
                    && app.marcar_notas.is_none();

                if let (true, true, Some(posicion)) = (vista_activa, sin_ventanas, cursor) {
                    frame.set_cursor_position(posicion);
                }
            }
        }

        draw_linea_fechas(frame, app, linea_fechas);
    }

    draw_linea_inferior(
        frame,
        app,
        linea_inferior,
    );

    //
    // La ayuda se dibuja encima de los paneles, sin
    // limpiar el resto de la pantalla.
    //
    if app.ayuda_visible {
        draw_pantalla_ayuda(
            frame,
            estilo_info,
            app.panel_activo,
        );
    }

    if let Some(dialogo) = &app.formulario_rama {
        draw_formulario_rama(frame, estilo_info, dialogo);
    }

    if let Some(dialogo) = &app.eliminar_rama {
        draw_eliminar_rama(frame, estilo_info, dialogo);
    }

    if let Some(dialogo) = &app.eliminar_nota {
        draw_eliminar_nota(frame, estilo_info, dialogo);
    }

    if let Some(dialogo) = &app.formulario_bd {
        draw_formulario_bd(frame, estilo_info, dialogo);
    }

    if let Some(dialogo) = &app.exportar_rama {
        draw_exportar_rama(frame, estilo_info, dialogo);
    }

    if let Some(ajustes) = app.ajustes.as_mut() {
        //
        // Con el selector de ficheros encima (Importar),
        // sin el cursor de Ajustes.
        //
        let con_cursor = app.selector_bd.is_none();
        draw_ajustes(frame, estilo_info, ajustes, con_cursor);
    }

    let estilo_edicion = app.colores.edicion_nota.estilo();

    if let Some(dialogo) = &app.editar_titulo {
        draw_editar_titulo(frame, estilo_edicion, app.edicion_notas.ancho, dialogo);
    }

    if let Some(buscar) = &app.buscar {
        draw_buscar(frame, estilo_edicion, app.edicion_notas.ancho, buscar);
    }
    let edicion_notas = app.edicion_notas;

    if let Some(dialogo) = app.nueva_nota.as_mut() {
        draw_nueva_nota(
            frame,
            estilo_edicion,
            edicion_notas,
            dialogo,
        );

        if let Some(si) = dialogo.descartar {
            draw_descartar_cambios(frame, estilo_info, si, dialogo.id_nota.is_some());
        }
    }

    if let Some(selector) = app.selector_bd.as_mut() {
        draw_selector_bd(frame, estilo_info, selector);
    }

    if let Some(aviso) = &app.aviso_bd {
        draw_aviso_bd(frame, estilo_info, aviso);
    }

    if let Some(aviso) = &app.aviso_huerfanas {
        draw_aviso_huerfanas(frame, estilo_info, aviso);
    }
}

// ======================================================
// Línea inferior: una sola línea centrada, sin borde,
// con el mensaje pendiente (si lo hay) seguido de los
// atajos de Ayuda, Nueva db, Otra .db y Salir. Con `mensaje_solo` el mensaje
// se muestra sin los atajos.
// ======================================================

const SEPARADOR: &str = " | ";

//
// Con la pantalla estrecha los atajos se escriben
// "Ctrl+a" en lugar de "Ctrl + a": se usa la forma larga
// solo si la línea cabe dejando LINEA_INFERIOR_HOLGURA
// columnas libres (en el ancho mínimo, 100, va la corta).
//
const LINEA_INFERIOR_HOLGURA: usize = 20;

fn draw_linea_inferior(
    frame: &mut Frame,
    app: &App,
    area: Rect,
) {
    let ancho = area.width as usize;

    let larga = spans_linea_inferior(app, false);
    let ancho_larga: usize = larga.iter().map(|span| span.width()).sum();

    let spans = if ancho_larga + LINEA_INFERIOR_HOLGURA <= ancho {
        larga
    } else {
        spans_linea_inferior(app, true)
    };

    frame.render_widget(
        Paragraph::new(recortar_spans(spans, ancho))
            .alignment(Alignment::Center),
        area,
    );
}

fn spans_linea_inferior(
    app: &App,
    compacta: bool,
) -> Vec<Span<'static>> {

    let atajo = |tecla: &str, descripcion: &str| {
        if compacta {
            atajo_inferior(&tecla.replace(" + ", "+"), descripcion)
        } else {
            atajo_inferior(tecla, descripcion)
        }
    };

    let mut spans = Vec::new();

    if let Some(mensaje) = &app.mensaje {
        spans.push(Span::raw(mensaje.clone()));

        if !app.mensaje_solo {
            spans.push(Span::raw(SEPARADOR));
        }
    }

    //
    // Con cualquier ventana abierta, en la línea inferior
    // solo van sus teclas, nunca los atajos generales
    // (que entonces no funcionan). Las ventanas con
    // botones (preguntas y avisos), el selector de bases
    // (lleva sus teclas dentro) y la ayuda la dejan vacía,
    // salvo el mensaje.
    //
    let con_botones = app.ayuda_visible
        || app.eliminar_rama.is_some()
        || app.eliminar_nota.is_some()
        || app.selector_bd.is_some()
        || app.aviso_bd.is_some()
        || app.aviso_huerfanas.is_some();

    if con_botones {
        //
        // Sin teclas detrás, el mensaje no lleva " | ".
        //
        if app.mensaje.is_some() && !app.mensaje_solo {
            spans.pop();
        }

        return spans;
    }

    //
    // Ventanas donde se escribe (sin botones): Tab entre
    // campos, Enter acepta y Esc cancela.
    //
    let formulario = if app.buscar.is_some() {
        Some((false, "Para buscar"))
    } else if app.formulario_rama.is_some() {
        Some((true, "Para guardar"))
    } else if app.formulario_bd.is_some() {
        Some((true, "Para crear"))
    } else if app.exportar_rama.is_some() {
        Some((false, "Para exportar"))
    } else if app.editar_titulo.is_some() {
        Some((false, "Para guardar"))
    } else {
        None
    };

    //
    // Ajustes: Ctrl + a aplica (guarda) y Esc vuelve sin
    // guardar nada; Enter, en los colores, abre
    // el selector de colores (con sus propias teclas).
    //
    if let Some(ajustes) = &app.ajustes {
        if app.mensaje.is_none() || !app.mensaje_solo {
            if ajustes.exportar.is_some() {
                spans.extend(atajo("Enter", "Exportar"));
                spans.push(Span::raw(SEPARADOR));
                spans.extend(atajo("Esc", "Volver"));
            } else if ajustes.selector_color.is_some() {
                spans.extend(atajo("← ↑ ↓ →", "Para elegir"));
                spans.push(Span::raw(SEPARADOR));
                spans.extend(atajo("Enter", "Para seleccionar"));
                spans.push(Span::raw(SEPARADOR));
                spans.extend(atajo("Esc", "Para volver"));
            } else {
                spans.extend(atajo("Tab", "Cambiar de campo"));
                spans.push(Span::raw(SEPARADOR));

                if ajustes.campo_es_color() {
                    spans.extend(atajo("Enter", "Menú colores"));
                    spans.push(Span::raw(SEPARADOR));
                }

                if ajustes.boton_activo().is_some() {
                    spans.extend(atajo("← →", "Cambiar de botón"));
                    spans.push(Span::raw(SEPARADOR));
                }

                match ajustes.boton_activo() {
                    Some(BotonAjustes::Exportar) => {
                        spans.extend(atajo("Enter", "Exportar colores y tamaños"));
                        spans.push(Span::raw(SEPARADOR));
                    }
                    Some(BotonAjustes::Importar) => {
                        spans.extend(atajo("Enter", "Importar colores y tamaños"));
                        spans.push(Span::raw(SEPARADOR));
                    }
                    None => {}
                }

                spans.extend(atajo(&teclas::APLICAR_AJUSTES.texto(), "Aplicar"));
                spans.push(Span::raw(SEPARADOR));
                spans.extend(atajo("Esc", "Volver"));
            }
        }

        return spans;
    }

    if let Some((con_tab, enter)) = formulario {
        if app.mensaje.is_none() || !app.mensaje_solo {
            if con_tab {
                spans.extend(atajo("Tab", "Para cambiar de campo"));
                spans.push(Span::raw(SEPARADOR));
            }

            spans.extend(atajo("Enter", enter));
            spans.push(Span::raw(SEPARADOR));
            spans.extend(atajo("Esc", "Para cancelar"));
        }

        return spans;
    }

    //
    // Resultados de la búsqueda: sus teclas.
    //
    if app.resultados.is_some() {
        if app.mensaje.is_none() || !app.mensaje_solo {
            spans.extend(atajo("Tab", "Cambias de panel"));
            spans.push(Span::raw(SEPARADOR));
            spans.extend(atajo("Enter", "Ir a la nota"));
            spans.push(Span::raw(SEPARADOR));
            spans.extend(atajo(&teclas::BUSCAR.texto(), "Nueva búsqueda"));
            spans.push(Span::raw(SEPARADOR));
            spans.extend(atajo("Esc", "Volver"));
        }

        return spans;
    }

    //
    // Con "Nueva nota" abierto: sus teclas. Con
    // "¿Descartar los cambios?" la línea queda vacía.
    //
    if let Some(nota) = &app.nueva_nota {
        if app.mensaje.is_none() || !app.mensaje_solo {
            if nota.descartar.is_none() {
                spans.extend(atajo("Tab", "Para cambiar de campo"));
                spans.push(Span::raw(SEPARADOR));
                spans.extend(atajo(&teclas::GUARDAR_NOTA.texto(), "Para guardar"));
                spans.push(Span::raw(SEPARADOR));
                spans.extend(atajo("Esc", "Para cancelar"));
            }
        }

        return spans;
    }

    //
    // Marcando varias notas: cuántas hay marcadas y sus
    // teclas.
    //
    let marcando = app.marcar_notas.as_ref().filter(|_| {
        app.eliminar_nota.is_none() && app.mover_nota.is_none()
    });

    if let Some(marcar) = marcando {
        if app.mensaje.is_none() || !app.mensaje_solo {
            spans.push(Span::raw(format!(
                "Marcadas {} de {}",
                marcar.marcadas.len(),
                app.notas.len()
            )));
            spans.push(Span::raw(SEPARADOR));

            match marcar.accion {
                Some(accion) => {
                    let enter = match accion {
                        AccionMarcar::Borrar => "Para borrar",
                        AccionMarcar::Trasladar => "Para trasladar",
                        AccionMarcar::Duplicar => "Para duplicar",
                    };

                    spans.extend(atajo("Espacio", "Para marcar"));
                    spans.push(Span::raw(SEPARADOR));
                    spans.extend(atajo("Enter", enter));
                    spans.push(Span::raw(SEPARADOR));
                    spans.extend(atajo("Esc", "Para cancelar"));
                }

                //
                // Entrado con Shift + Inicio / Fin / ↑ / ↓:
                // la acción se elige con su tecla (en la
                // papelera no se duplica).
                //
                None => {
                    spans.extend(atajo(&teclas::TRASLADAR_VARIAS.texto(), "Trasladar"));
                    spans.push(Span::raw(SEPARADOR));

                    if !app.notas_en_papelera() {
                        spans.extend(atajo(&teclas::DUPLICAR_VARIAS.texto(), "Duplicar"));
                        spans.push(Span::raw(SEPARADOR));
                    }

                    spans.extend(atajo("Shift + Del", "Eliminar"));
                    spans.push(Span::raw(SEPARADOR));
                    spans.extend(atajo("Esc", "Cancelar"));
                }
            }
        }

        return spans;
    }

    //
    // Moviendo una nota, sus teclas.
    //
    if let Some(mover) = app.mover_nota.as_ref() {
        if app.mensaje.is_none() || !app.mensaje_solo {
            let enter = match (mover.duplicar, mover.varias.len() > 1) {
                (true, true) => "Para duplicar las notas",
                (true, false) => "Para duplicar la nota",
                (false, true) => "Para mover las notas",
                (false, false) => "Para mover la nota",
            };

            spans.extend(atajo("↑ ↓", "Para elegir"));
            spans.push(Span::raw(SEPARADOR));
            spans.extend(atajo("Enter", enter));
            spans.push(Span::raw(SEPARADOR));
            spans.extend(atajo("Esc", "Para cancelar"));
        }

        return spans;
    }

    //
    // Con el panel "Destino" abierto, sus teclas.
    //
    if let Some(dialogo) = app.trasladar_rama.as_ref() {
        if app.mensaje.is_none() || !app.mensaje_solo {
            let (enter, esc) = if dialogo.duplicar {
                ("Para duplicar", "Para cancelar")
            } else {
                ("Para trasladar", "Para volver")
            };

            spans.extend(atajo("↑ ↓", "Para elegir"));
            spans.push(Span::raw(SEPARADOR));
            spans.extend(atajo("Enter", enter));
            spans.push(Span::raw(SEPARADOR));
            spans.extend(atajo("Esc", esc));
        }

        return spans;
    }

    if app.mensaje.is_none() || !app.mensaje_solo {
        spans.extend(atajo(&teclas::AYUDA.texto(), "Ayuda"));
        spans.push(Span::raw(SEPARADOR));
        spans.extend(atajo(&teclas::NUEVA_BD.texto(), "Nueva db"));
        spans.push(Span::raw(SEPARADOR));
        spans.extend(atajo(&teclas::OTRA_BD.texto(), "Otra .db"));
        spans.push(Span::raw(SEPARADOR));

        //
        // Ajustes: solo con un .db abierto.
        //
        if app.titulo_bd.is_some() {
            spans.extend(atajo(&teclas::AJUSTES.texto(), "Ajustes"));
            spans.push(Span::raw(SEPARADOR));
        }

        spans.extend(atajo(&teclas::SALIR.texto(), "Salir"));
    }

    spans
}

// ======================================================
// Como `recortar`, pero para una línea con varios
// estilos: si no cabe en `ancho` se corta y termina en
// "…", conservando el estilo de cada parte.
// ======================================================

fn recortar_spans(
    spans: Vec<Span<'static>>,
    ancho: usize,
) -> Line<'static> {

    let total: usize = spans.iter().map(|span| span.width()).sum();

    if total <= ancho {
        return Line::from(spans);
    }

    let limite = ancho.saturating_sub(1);
    let mut resultado = Vec::new();
    let mut usado = 0;

    for span in spans {

        let ancho_span = span.width();

        if usado + ancho_span <= limite {
            usado += ancho_span;
            resultado.push(span);
            continue;
        }

        //
        // Lo que cabe de este span, y el "…" detrás.
        //
        let mut texto = String::new();

        for c in span.content.chars() {
            let ancho_c = c.width().unwrap_or(0);

            if usado + ancho_c > limite {
                break;
            }

            usado += ancho_c;
            texto.push(c);
        }

        texto.push('…');

        resultado.push(Span::styled(texto, span.style));
        return Line::from(resultado);
    }

    Line::from(resultado)
}

// Formato: "(tecla) Descripción", con la tecla en negrita.
fn atajo_inferior(
    tecla: &str,
    descripcion: &str,
) -> Vec<Span<'static>> {

    vec![
        Span::raw("("),
        Span::styled(tecla.to_string(), Style::new().bold()),
        Span::raw(") "),
        Span::raw(descripcion.to_string()),
    ]
}

// ======================================================
// Pantalla de ayuda (Ctrl + a): se dibuja encima de los
// paneles, sin limpiar el resto de la pantalla, y explica
// las teclas del panel activo, una por línea. Se cierra
// solo con Esc.
//
//   Título del panel
//   Línea "▔" del mismo ancho que el título
//   Ayuda de cada tecla
//   (una línea en blanco)
//   La búsqueda con F8 (ayuda_buscar), común a los tres
//   paneles, centrada
//   (una línea en blanco)
//   (Esc) Para volver
//
// Panel titulado "Ayuda - Estructura", "Ayuda - Notas" o
// "Ayuda - Vista de la Nota" y sin negrita. El texto forma
// una "caja" del ancho de su línea más larga: el título
// va centrado en la caja, las ayudas a la izquierda y
// "(Esc) Para volver" a la derecha. La caja se dibuja
// dentro de un panel con borde doble, centrado en la
// pantalla y con un margen interior (AYUDA_MARGEN_*)
// entre el borde y el texto; arriba no hay margen: el
// título va pegado al borde superior.
// ======================================================

// ======================================================
// Panel "Destino" (Ctrl + t): ocupa toda la columna
// derecha y muestra el árbol sin los destinos imposibles.
// Las líneas (│, ├─, └─) se recalculan para las ramas
// que quedan. El padre actual va en gris oscuro.
// ======================================================

const PANEL_TRASLADAR_ANCHO: u16 = 50;

fn draw_destino(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    hueco_barra: bool,
) {
    let Some(dialogo) = app.trasladar_rama.as_mut() else {
        return;
    };

    //
    // Con los colores de Estructura: muestra el mismo árbol.
    //
    let titulo = if dialogo.duplicar {
        "Selecciona dónde duplicar la rama"
    } else {
        "Destino"
    };

    let bloque = crear_bloque(titulo, true, app.colores.estructura.estilo());

    let interior = bloque.inner(area);

    dialogo.filas = interior.height as usize;

    //
    // Barra de scroll con el mismo criterio que en
    // Estructura: el hueco se reserva siempre con pantalla
    // de ANCHO_BARRA_SCROLL columnas o más, y la barra se
    // dibuja solo si las ramas no caben en el panel.
    //
    let con_barra = hueco_barra
        && dialogo.lineas.len() > dialogo.filas;

    let zona_ramas = if hueco_barra {
        Rect {
            x: interior.x + 2,
            width: interior.width.saturating_sub(2),
            ..interior
        }
    } else {
        interior
    };

    let ancho = zona_ramas.width as usize;

    let items: Vec<ListItem> = lineas_destino(&app.nodos_arbol, dialogo, ancho);

    frame.render_widget(bloque, area);

    ajustar_desplazamiento_lista(&mut dialogo.estado, items.len(), zona_ramas.height as usize);

    frame.render_stateful_widget(
        List::new(items)
            .highlight_style(Style::new().reversed()),
        zona_ramas,
        &mut dialogo.estado,
    );

    if con_barra {
        let mut estado_barra = ScrollbarState::new(dialogo.lineas.len())
            .viewport_content_length(dialogo.filas)
            .position(dialogo.estado.selected().unwrap_or(0));

        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalLeft)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("█")
                .track_style(Style::new().dark_gray())
                .thumb_style(Style::new().dark_gray()),
            interior,
            &mut estado_barra,
        );
    }
}

fn lineas_destino(
    nodos: &[crate::tree::NodoArbol],
    dialogo: &TrasladarRama,
    ancho: usize,
) -> Vec<ListItem<'static>> {
    let niveles: Vec<usize> = dialogo
        .lineas
        .iter()
        .map(|&indice| nodos[indice].nivel)
        .collect();

    let prefijos = prefijos_arbol(&niveles);

    dialogo
        .lineas
        .iter()
        .zip(&dialogo.validas)
        .zip(prefijos)
        .map(|((&indice, &valida), prefijo)| {
            let mut nodo = nodos[indice].clone();

            nodo.prefijo = prefijo;

            let linea = nodo.linea(ancho, false, false);

            if valida {
                ListItem::new(linea)
            } else {
                ListItem::new(linea).dark_gray()
            }
        })
        .collect()
}

// ======================================================
// Líneas del árbol (│, ├─, └─) para una lista de ramas
// en preorden dada por sus niveles, igual que las que
// construye tree.rs: nivel 0 sin prefijo, nivel 1 solo
// el conector y, por debajo, "│  " o "   " por cada
// antecesor según tenga o no más hermanos detrás.
// ======================================================

fn prefijos_arbol(niveles: &[usize]) -> Vec<String> {

    //
    // ultimo[i]: no hay otra rama del mismo nivel detrás
    // antes de volver a un nivel menor. Se calcula de
    // atrás hacia delante.
    //
    let mut ultimo = vec![true; niveles.len()];
    let mut hay_detras: Vec<bool> = Vec::new();

    for (i, &nivel) in niveles.iter().enumerate().rev() {

        hay_detras.resize(nivel + 1, false);

        ultimo[i] = !hay_detras[nivel];
        hay_detras[nivel] = true;
    }

    //
    // Hacia delante: tramo de cada antecesor y conector.
    //
    let mut tramos: Vec<&str> = Vec::new();
    let mut prefijos = Vec::with_capacity(niveles.len());

    for (i, &nivel) in niveles.iter().enumerate() {

        tramos.truncate(nivel.saturating_sub(1));

        if nivel == 0 {
            prefijos.push(String::new());
            continue;
        }

        let conector = if ultimo[i] { "└─" } else { "├─" };

        prefijos.push(format!("{}{}", tramos.concat(), conector));

        tramos.push(if ultimo[i] { "   " } else { "│  " });
    }

    prefijos
}

// ======================================================
// Texto de "Vista de la Nota", partido en filas como en
// el editor de la nota. A la izquierda deja siempre dos
// columnas para la barra de scroll (la barra y un
// espacio); la barra solo se dibuja si el texto no cabe.
// Se recorre con ↑ ↓, Inicio, Fin, RePág y AvPág.
// ======================================================

fn draw_texto_vista(
    frame: &mut Frame,
    vista: &mut NotaVista,
    interior: Rect,
) {
    let zona_texto = Rect {
        x: interior.x + 2,
        width: interior.width.saturating_sub(2),
        ..interior
    };

    if zona_texto.width == 0 || zona_texto.height == 0 {
        return;
    }

    let lineas: Vec<String> = vista.texto.split('\n').map(str::to_string).collect();

    let filas = partir_en_filas(&lineas, zona_texto.width as usize);

    vista.filas = zona_texto.height as usize;
    vista.total = filas.len();

    //
    // Al cambiar el tamaño de la pantalla el texto puede
    // ocupar menos filas.
    //
    vista.desplazamiento = vista.desplazamiento.min(vista.desplazamiento_maximo());

    let visibles: Vec<Line> = filas
        .iter()
        .skip(vista.desplazamiento)
        .take(vista.filas)
        .map(|fila| {
            Line::from(
                lineas[fila.linea]
                    .chars()
                    .skip(fila.inicio)
                    .take(fila.fin - fila.inicio)
                    .collect::<String>(),
            )
        })
        .collect();

    frame.render_widget(Paragraph::new(visibles), zona_texto);

    if vista.total > vista.filas {
        //
        // Posiciones posibles: de 0 a desplazamiento_maximo.
        //
        let mut estado_barra = ScrollbarState::new(vista.desplazamiento_maximo() + 1)
            .viewport_content_length(vista.filas)
            .position(vista.desplazamiento);

        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalLeft)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("█")
                .track_style(Style::new().dark_gray())
                .thumb_style(Style::new().dark_gray()),
            interior,
            &mut estado_barra,
        );
    }
}

// ======================================================
// Línea de fechas, entre "Notas" y "Vista de la Nota", centrada:
//
//   Creada el 07.11.2026 16:04 - Modificada el --
//
// con las etiquetas en negrita. Siempre que haya una nota cargada en "Vista
// de la Nota", esté o no activo el panel; si no, vacía. Lleva los colores
// del panel "Notas".
// ======================================================

const LINEA_FECHAS_ALTO: u16 = 1;

const SIN_FECHA: &str = "--";

fn draw_linea_fechas(
    frame: &mut Frame,
    app: &App,
    area: Rect,
) {
    //
    // Con los colores del panel "Notas": la línea se pinta
    // entera aunque no haya nota cargada.
    //
    let estilo = app.colores.notas.estilo();

    let Some(nota) = app.nota_en_vista() else {
        frame.render_widget(Paragraph::new("").style(estilo), area);
        return;
    };

    let fecha = |valor: &str| {
        if valor.is_empty() { SIN_FECHA.to_string() } else { valor.to_string() }
    };

    let spans = vec![
        Span::styled("Creada el", Style::new().bold()),
        Span::raw(format!(" {} - ", fecha(&nota.creada))),
        Span::styled("Modificada el", Style::new().bold()),
        Span::raw(format!(" {}", fecha(&nota.modificada))),
    ];

    frame.render_widget(
        Paragraph::new(recortar_spans(spans, area.width as usize))
            .alignment(Alignment::Center)
            .style(estilo),
        area,
    );
}

const AYUDA_MARGEN_HORIZONTAL: u16 = 3;

const AYUDA_LICENCIA: &str = "GNU GPLv3";

const AYUDA_AUTOR: &str = "san por BlackBitUser";

// Separación mínima entre los tres textos del pie de la
// ayuda (autor, versión y licencia, "(Esc) Para volver").
const AYUDA_PIE_SEPARACION: usize = 3;

fn ayuda_buscar() -> String {
    format!("Con <{}> buscas notas por su título.", teclas::BUSCAR.texto())
}

fn draw_pantalla_ayuda(
    frame: &mut Frame,
    estilo: Style,
    panel: PanelActivo,
) {
    let (titulo, ayudas) = ayuda_panel(panel);

    //
    // Filas del interior del panel (sin bordes):
    //   - una en blanco bajo el borde superior,
    //   - el título y su línea de "▔",
    //   - las ayudas, justo debajo (dos filas por debajo
    //     del título),
    //   - ayuda_buscar(), una fila en blanco y "(Esc) Para
    //     volver",
    //   - una en blanco sobre el borde inferior.
    //
    let interior_ancho = AYUDA_ANCHO.saturating_sub(2);
    let interior_alto = AYUDA_ALTO.saturating_sub(2) as usize;

    let mut lineas = vec![
        Line::default(),
        Line::from(titulo).centered(),
        Line::from("▔".repeat(Line::from(titulo).width())).centered(),
    ];

    lineas.extend(ayudas.into_iter().map(Line::from));

    //
    // Hueco hasta las cuatro filas finales (nota, fila en
    // blanco, Esc y fila en blanco). Si las ayudas no
    // caben, se recortan.
    //
    let filas_arriba = interior_alto.saturating_sub(4);

    lineas.truncate(filas_arriba);

    while lineas.len() < filas_arriba {
        lineas.push(Line::default());
    }

    lineas.push(Line::from(ayuda_buscar()).centered());

    lineas.push(Line::default());

    //
    // Penúltima fila, con tres textos independientes a la
    // misma altura: el autor a la izquierda, la versión y
    // la licencia centradas y "(Esc) Para volver" a la
    // derecha. Se añade cuando ya se sabe el ancho de la
    // caja.
    //
    let pie_izquierda = vec![Span::raw(AYUDA_AUTOR)];

    let pie_centro = vec![
        Span::raw(format!("v.{}", VERSION_SAN)),
        Span::raw(SEPARADOR),
        Span::raw(AYUDA_LICENCIA),
    ];

    let pie_derecha = atajo_inferior("Esc", "Para volver");

    let ancho_spans = |spans: &[Span]| -> usize { spans.iter().map(|span| span.width()).sum() };

    let ancho_izquierda = ancho_spans(&pie_izquierda);
    let ancho_centro = ancho_spans(&pie_centro);
    let ancho_derecha = ancho_spans(&pie_derecha);

    //
    // Ancho mínimo para que el centro quede centrado con
    // al menos AYUDA_PIE_SEPARACION columnas a cada lado.
    //
    let ancho_minimo = ancho_centro
        + 2 * (ancho_izquierda.max(ancho_derecha) + AYUDA_PIE_SEPARACION)
        + 1;

    let ancho = lineas
        .iter()
        .map(|linea| linea.width())
        .max()
        .unwrap_or(0)
        .max(ancho_minimo);

    let inicio_centro = (ancho - ancho_centro) / 2;

    let mut pie = pie_izquierda;
    pie.push(Span::raw(" ".repeat(inicio_centro - ancho_izquierda)));
    pie.extend(pie_centro);
    pie.push(Span::raw(" ".repeat(ancho - inicio_centro - ancho_centro - ancho_derecha)));
    pie.extend(pie_derecha);

    lineas.push(Line::from(pie));
    lineas.push(Line::default());

    let ancho = ancho as u16;

    //
    // El panel tiene un tamaño fijo (AYUDA_ANCHO x
    // AYUDA_ALTO) y la caja de texto va centrada dentro
    // en horizontal.
    //
    let caja = centrar(frame.area(), AYUDA_ANCHO, AYUDA_ALTO);

    //
    // El margen derecho completa el ancho para que el
    // interior mida justo `ancho` y "(Esc) Para volver"
    // acabe en el borde derecho de la caja.
    //
    let margen_izquierdo = (interior_ancho.saturating_sub(ancho) / 2)
        .max(AYUDA_MARGEN_HORIZONTAL);

    let margen_derecho = interior_ancho
        .saturating_sub(ancho + margen_izquierdo)
        .max(AYUDA_MARGEN_HORIZONTAL);

    let bloque = Block::default()
        .title(match panel {
            PanelActivo::Estructura => " Ayuda - Estructura ",
            PanelActivo::Notas => " Ayuda - Notas ",
            PanelActivo::VistaNota => " Ayuda - Vista de la Nota ",
        })
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .padding(Padding::new(
            margen_izquierdo,
            margen_derecho,
            0,
            0,
        ));

    //
    // Se borra solo el hueco del panel para que no se vea
    // lo que hay debajo.
    //
    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );
}

// ======================================================
// Ayuda de cada panel: título y una línea por tecla.
// Cada línea termina en punto y las teclas o
// combinaciones van entre "<" y ">".
// ======================================================

fn ayuda_panel(
    panel: PanelActivo,
) -> (&'static str, Vec<String>) {

    //
    // Texto de un atajo de teclas.rs, entre "<" y ">".
    //
    let t = |tecla: teclas::Tecla| format!("<{}>", tecla.texto());

    let cambio_panel = [
        "Para cambiar de panel usa la tecla <Tabulador>.".to_string(),
        "<Shift + Tabulador>, para volver al panel anterior.".to_string(),
    ];

    match panel {

        PanelActivo::Estructura => {

            let mut ayudas = cambio_panel.to_vec();

            ayudas.extend([
                "Usa las teclas de cursor <arriba> y <abajo> para irte por las ramas.".to_string(),
                "Puedes usar las teclas... <Inicio>, <Fin>, <RePág> y <AvPág>.".to_string(),
                "Con <Enter> ves las notas de la rama en el panel Notas.".to_string(),
                "Con las teclas <+> y <-> expandes y contraes la rama.".to_string(),
                "Con la <barra espaciadora> alternas entre expandir y contraer la rama.".to_string(),
                "Con la tecla <Ins> añades una rama nueva dentro de la seleccionada.".to_string(),
                format!("{} para editar el icono y el nombre de la rama.", t(teclas::EDITAR)),
                "Para eliminar una rama usa la tecla <Del>.".to_string(),
                format!("Con {} trasladar ramas.", t(teclas::TRASLADAR)),
                format!("Puedes duplicar una rama con {}.", t(teclas::DUPLICAR)),
                format!(
                    "Con {} exportas y con {} importas ramas y notas.",
                    t(teclas::EXPORTAR_RAMA),
                    t(teclas::IMPORTAR_RAMA)
                ),
            ]);

            ("Panel estructura de árbol.", ayudas)
        }

        PanelActivo::Notas => (
            "Panel notas.",
            [
                cambio_panel.as_slice(),
                &[
                    "Muévete por las notas con las teclas de cursor <arriba> y <abajo>.".to_string(),
                    "Puedes usar las teclas... <Inicio>, <Fin>, <RePág> y <AvPág>.".to_string(),
                    format!("Con {} editas el título de la nota.", t(teclas::EDITAR)),
                    "Pulsa <Enter> para mostrar la nota en el panel inferior.".to_string(),
                    "La tecla <Ins> inserta una nueva nota.".to_string(),
                    "Para eliminar una nota utiliza la tecla <Del>.".to_string(),
                    "Con <Shift + Del> marcas varias notas para borrar.".to_string(),
                    format!("Mueve una nota con {} a otra rama.", t(teclas::TRASLADAR)),
                    format!("{} trasladas varias notas.", t(teclas::TRASLADAR_VARIAS)),
                    format!("Para duplicar una nota usa {}.", t(teclas::DUPLICAR)),
                    format!("Y {} para duplicar varias.", t(teclas::DUPLICAR_VARIAS)),
                ],
            ]
            .concat(),
        ),

        PanelActivo::VistaNota => (
            "Panel vista de la nota.",
            [
                cambio_panel.as_slice(),
                &[
                    "Con <Enter> editas la nota.".to_string(),
                    "Recorre la nota con las teclas de cursor <arriba> y <abajo>.".to_string(),
                    "Puedes usar las teclas... <Inicio>, <Fin>, <RePág> y <AvPág>.".to_string(),
                    "También puedes seleccionar el texto que necesites y copiarlo con <Ctrl + c>.".to_string(),
                ],
            ]
            .concat(),
        ),
    }
}

// ======================================================
// Ventana "Nueva rama" (tecla Ins) y "Editar rama"
// (Ctrl + r): panel con borde
// redondeado, centrado en la pantalla, que pide el
// código del icono y el nombre de la rama:
//
//   (tres líneas en blanco)
//   Icono   [U+1F4C2   ]  📂
//   (una línea en blanco)
//   Nombre  [Proyectos                          ]
//   (tres líneas en blanco)
//
// Los campos van entre "[" y "]" y empiezan en la misma
// columna; el campo activo es el que tiene el cursor.
// Sin botones: Tab pasa de un campo a otro, Enter guarda
// y Esc cancela (las teclas van en la línea inferior).
// Los errores se muestran en la línea inferior y la
// ventana sigue abierta.
// ======================================================

const FORMULARIO_RAMA_ANCHO: usize = 57;
const FORMULARIO_RAMA_ETIQUETA: usize = 8;
const FORMULARIO_RAMA_ANCHO_ICONO: usize = 10;

// Posición (fila dentro del panel) de cada campo.
const FORMULARIO_RAMA_FILA_ICONO: u16 = 3;
const FORMULARIO_RAMA_FILA_NOMBRE: u16 = 5;

fn draw_formulario_rama(
    frame: &mut Frame,
    estilo: Style,
    dialogo: &FormularioRama,
) {
    let ancho = FORMULARIO_RAMA_ANCHO;

    //
    // Ancho interior del campo del nombre: lo que queda
    // tras la etiqueta y los corchetes.
    //
    let ancho_nombre = ancho - FORMULARIO_RAMA_ETIQUETA - 2;

    let (icono_spans, cursor_icono) = campo_spans(
        &dialogo.icono,
        FORMULARIO_RAMA_ANCHO_ICONO,
        dialogo.campo == CampoRama::Icono,
    );

    let (nombre_spans, cursor_nombre) = campo_spans(
        &dialogo.nombre,
        ancho_nombre,
        dialogo.campo == CampoRama::Nombre,
    );

    let lineas = vec![
        Line::default(),
        Line::default(),
        Line::default(),
        linea_campo(
            format!("{:<1$}[", "Icono", FORMULARIO_RAMA_ETIQUETA),
            icono_spans,
            format!("]  {}", vista_previa_icono(&dialogo.icono.texto)),
        ),
        Line::default(),
        linea_campo(
            format!("{:<1$}[", "Nombre", FORMULARIO_RAMA_ETIQUETA),
            nombre_spans,
            "]".to_string(),
        ),
        Line::default(),
        Line::default(),
        Line::default(),
    ];

    //
    // Tamaño del panel: texto + margen lateral + bordes.
    // Arriba y abajo los márgenes ya son líneas en blanco.
    //
    let caja = centrar(
        frame.area(),
        ancho as u16 + 2 * AYUDA_MARGEN_HORIZONTAL + 2,
        lineas.len() as u16 + 2,
    );

    let bloque = Block::default()
        .title(match dialogo.modo {
            ModoRama::Nueva { .. } => " Nueva rama ",
            ModoRama::Editar { .. } => " Editar rama ",
        })
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(AYUDA_MARGEN_HORIZONTAL));

    let interior = bloque.inner(caja);

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );

    //
    // Cursor en el campo activo, tras el "[".
    //
    let (fila, columna) = match dialogo.campo {
        CampoRama::Icono => (FORMULARIO_RAMA_FILA_ICONO, cursor_icono),
        CampoRama::Nombre => (FORMULARIO_RAMA_FILA_NOMBRE, cursor_nombre),
    };

    frame.set_cursor_position(Position::new(
        interior.x + FORMULARIO_RAMA_ETIQUETA as u16 + 1 + columna as u16,
        interior.y + fila,
    ));
}

// ======================================================
// Panel "Editar título" (Ctrl + r en Notas): borde
// doble, centrado, de ANCHO_EDICION_NOTAS columnas (o la
// pantalla, si es menor) y 5 filas, con los colores de
// "Nueva nota" (PANEL_EDICION_NOTA_* de TB_PREFERENCIAS):
//
//   ╔ Editar título ═══════════════════════════════╗
//   ║                                              ║
//   ║ [Título de la nota                         ] ║
//   ║                                              ║
//   ╚══════════════════════════════════════════════╝
//
// Sin botones: Enter guarda y Esc cancela (las teclas van
// en la línea inferior).
// ======================================================

const EDITAR_TITULO_ALTO: u16 = 5;
const EDITAR_TITULO_FILA_CAMPO: u16 = 1;

fn draw_editar_titulo(
    frame: &mut Frame,
    estilo: Style,
    ancho: u16,
    dialogo: &EditarTitulo,
) {
    let caja = centrar(frame.area(), ancho, EDITAR_TITULO_ALTO);

    let bloque = Block::default()
        .title(" Editar título ")
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .padding(Padding::horizontal(1))
        .style(estilo);

    let interior = bloque.inner(caja);

    //
    // El campo ocupa toda la línea, entre [ y ].
    //
    let ancho_campo = (interior.width as usize).saturating_sub(2);

    let (titulo_spans, cursor) = campo_spans(&dialogo.titulo, ancho_campo, true);

    let lineas = vec![
        Line::default(),
        linea_campo("[".to_string(), titulo_spans, "]".to_string()),
        Line::default(),
    ];

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );

    frame.set_cursor_position(Position::new(
        interior.x + 1 + cursor as u16,
        interior.y + EDITAR_TITULO_FILA_CAMPO,
    ));
}

// ======================================================
// Separación entre los botones ACEPTAR y CANCELAR. Con 4
// columnas la línea de botones mide 27 (impar), igual de
// paridad que el ancho de las dos ventanas (39 y 57), y
// queda exactamente centrada.
// ======================================================

const BOTONES_SEPARACION: &str = "    ";

// ======================================================
// Botón en modo texto: con el foco va entre "> <" y en
// negrita; sin él, con espacios para ocupar lo mismo.
// ======================================================

fn boton_texto(
    texto: &str,
    seleccionado: bool,
) -> Span<'static> {

    if seleccionado {
        Span::styled(format!("> {} <", texto), Style::new().bold())
    } else {
        Span::raw(format!("  {}  ", texto))
    }
}

// ======================================================
// Ventana "Eliminar rama" (tecla Del): panel con borde
// redondeado, centrado, con la pregunta, el nombre de la
// rama y dos botones en modo texto. El botón
// seleccionado va entre "> <" y en negrita; Tab (o ← →)
// cambia de botón y Enter ejecuta el seleccionado.
//
//   (tres líneas en blanco)
//        🚨 Eliminar rama 🚨
//        (🚨 Eliminar de forma permanente 🚨 si la rama
//         ya está en la papelera)
//   (una línea en blanco)
//           'Proyectos'
//   (tres líneas en blanco)
//     > ACEPTAR <     CANCELAR
//   (una línea en blanco)
//
// Tiene ELIMINAR_RAMA_MARGEN_EXTRA columnas más de margen
// a cada lado que el resto de ventanas.
// ======================================================

//
// Ancho mínimo impar, como la pregunta (19 columnas) y la
// línea de botones (27): así ambas quedan exactamente
// centradas, con el mismo hueco a cada lado.
//
const ELIMINAR_RAMA_ANCHO_MINIMO: usize = 39;
const ELIMINAR_RAMA_ANCHO_MAXIMO: usize = 80;
const ELIMINAR_RAMA_MARGEN_EXTRA: u16 = 5;

fn draw_eliminar_rama(
    frame: &mut Frame,
    estilo: Style,
    dialogo: &EliminarRama,
) {
    draw_eliminar(
        frame,
        estilo,
        "Eliminar rama",
        &dialogo.texto,
        true,
        dialogo.aceptar,
        dialogo.permanente,
    );
}

// ======================================================
// Ventana "Eliminar nota" (Del en Notas): la misma que
// "Eliminar rama", con el título de la nota entre
// comillas. Con varias notas marcadas (Shift + Del),
// "Eliminar notas" y "3 Notas marcadas", sin
// comillas.
// ======================================================

fn draw_eliminar_nota(
    frame: &mut Frame,
    estilo: Style,
    dialogo: &EliminarNota,
) {
    let varias = dialogo.varias.len() > 1;

    draw_eliminar(
        frame,
        estilo,
        if varias { "Eliminar notas" } else { "Eliminar nota" },
        &dialogo.titulo,
        !varias,
        dialogo.aceptar,
        dialogo.permanente,
    );
}

//
// Ventana común de "Eliminar rama" y "Eliminar nota":
// `accion` es a la vez el título del panel y la pregunta
// (salvo en la papelera, donde el borrado es definitivo).
//
fn draw_eliminar(
    frame: &mut Frame,
    estilo: Style,
    accion: &str,
    texto: &str,
    comillas: bool,
    aceptar: bool,
    permanente: bool,
) {
    let linea_botones = |separacion: &str| {
        Line::from(vec![
            boton_texto("ACEPTAR", aceptar),
            Span::raw(separacion.to_string()),
            boton_texto("CANCELAR", !aceptar),
        ])
        .centered()
    };

    let botones = linea_botones(BOTONES_SEPARACION);

    //
    // Dentro de la papelera el borrado es definitivo.
    //
    let texto_pregunta = if permanente {
        "Eliminar de forma permanente"
    } else {
        accion
    };

    let pregunta = Line::from(format!(
        "{0} {1} {0}",
        ICONO_ELIMINAR_RAMA,
        texto_pregunta
    ))
    .centered();

    //
    // Si el nombre es muy largo se recorta con "…".
    //
    let nombre = Line::from(if comillas {
        format!("'{}'", recortar(texto, ELIMINAR_RAMA_ANCHO_MAXIMO - 2))
    } else {
        recortar(texto, ELIMINAR_RAMA_ANCHO_MAXIMO)
    })
    .centered();

    let mut ancho = pregunta
        .width()
        .max(nombre.width())
        .max(botones.width())
        .max(ELIMINAR_RAMA_ANCHO_MINIMO);

    //
    // Si un nombre largo ensancha el panel, se ajusta la
    // paridad para que la pregunta siga centrada.
    //
    if (ancho - pregunta.width()) % 2 != 0 {
        ancho += 1;
    }

    //
    // Si el ancho ha quedado par, los botones (27, impar)
    // se separan una columna más para seguir centrados.
    //
    let botones = if (ancho - botones.width()) % 2 != 0 {
        linea_botones(&format!("{} ", BOTONES_SEPARACION))
    } else {
        botones
    };

    let lineas = vec![
        Line::default(),
        Line::default(),
        Line::default(),
        pregunta,
        Line::default(),
        nombre,
        Line::default(),
        Line::default(),
        Line::default(),
        botones,
        Line::default(),
    ];

    let margen = AYUDA_MARGEN_HORIZONTAL + ELIMINAR_RAMA_MARGEN_EXTRA;

    let caja = centrar(
        frame.area(),
        ancho as u16 + 2 * margen + 2,
        lineas.len() as u16 + 2,
    );

    let bloque = Block::default()
        .title(format!(" {} ", accion))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(margen));

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );
}

// ======================================================
// Ventana "Nueva base de datos" (Ctrl + n): como la de
// "Nueva rama", con el nombre del fichero (la extensión
// .db se añade sola) y la descripción:
//
//   (tres líneas en blanco)
//   Nombre       [notas                 ] .db
//   (una línea en blanco)
//   Descripción  [Pruebas de Simple Árbol de Notas  ]
//   (una línea en blanco)
//              Crear en "/home/<usuario>/san"
//   (una línea en blanco)
//
// Sin botones: Tab pasa de un campo a otro, Enter crea la
// base y Esc cancela (las teclas van en la línea
// inferior).
// ======================================================

const FORMULARIO_BD_ANCHO: usize = 57;
const FORMULARIO_BD_ETIQUETA: usize = 13;
const FORMULARIO_BD_ANCHO_NOMBRE: usize = 30;

const FORMULARIO_BD_FILA_NOMBRE: u16 = 3;
const FORMULARIO_BD_FILA_DESCRIPCION: u16 = 5;

fn draw_formulario_bd(
    frame: &mut Frame,
    estilo: Style,
    dialogo: &FormularioBd,
) {
    let ancho = FORMULARIO_BD_ANCHO;
    let ancho_descripcion = ancho - FORMULARIO_BD_ETIQUETA - 2;

    let (nombre_spans, cursor_nombre) = campo_spans(
        &dialogo.nombre,
        FORMULARIO_BD_ANCHO_NOMBRE,
        dialogo.campo == CampoBd::Nombre,
    );

    let (descripcion_spans, cursor_descripcion) = campo_spans(
        &dialogo.descripcion,
        ancho_descripcion,
        dialogo.campo == CampoBd::Descripcion,
    );

    //
    // La carpeta donde se crea, entre comillas (si no cabe,
    // recortada), como en "Exportar ajustes".
    //
    let carpeta = format!("Crear en \"{}\"", obtener_ruta_san().display());

    let lineas = vec![
        Line::default(),
        Line::default(),
        Line::default(),
        linea_campo(
            format!("{:<1$}[", "Nombre", FORMULARIO_BD_ETIQUETA),
            nombre_spans,
            format!("] .{}", BD_EXTENSION),
        ),
        Line::default(),
        linea_campo(
            format!("{:<1$}[", "Descripción", FORMULARIO_BD_ETIQUETA),
            descripcion_spans,
            "]".to_string(),
        ),
        Line::default(),
        Line::from(recortar(&carpeta, ancho)).centered(),
        Line::default(),
    ];

    let caja = centrar(
        frame.area(),
        ancho as u16 + 2 * AYUDA_MARGEN_HORIZONTAL + 2,
        lineas.len() as u16 + 2,
    );

    let bloque = Block::default()
        .title(" Nueva base de datos ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(AYUDA_MARGEN_HORIZONTAL));

    let interior = bloque.inner(caja);

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );

    let (fila, columna) = match dialogo.campo {
        CampoBd::Nombre => (FORMULARIO_BD_FILA_NOMBRE, cursor_nombre),
        CampoBd::Descripcion => (FORMULARIO_BD_FILA_DESCRIPCION, cursor_descripcion),
    };

    frame.set_cursor_position(Position::new(
        interior.x + FORMULARIO_BD_ETIQUETA as u16 + 1 + columna as u16,
        interior.y + fila,
    ));
}

// ======================================================
// Panel "Ajustes / Preferencias" (Ctrl + p): del tamaño
// de la pantalla mínima (MIN_SCREEN_WIDTH x
// MIN_SCREEN_HEIGHT) menos la línea superior y la
// inferior, que quedan libres. Una fila por parámetro,
// con la descripción a la izquierda y el campo al final:
//
//   Color de fondo del panel "Estructura".       [Black      ]
//
// La descripción de la base de datos va en tres filas
// (texto, campo a todo el ancho) y una línea la separa de
// los colores, que llevan el texto delante y el campo
// detrás, y una fila en blanco entre uno y otro:
//
//     Color de fondo...[#4d80e0     ]        Color del texto...[White      ]
//
// Los colores del panel Estructura van aparte, con su
// título ("Panel de Estructura."), entre dos líneas;
// otras líneas separan el resto de colores y, de dos en
// dos, los porcentajes y tamaños de edición
// (seccion_ajuste). El campo con el foco, en vídeo
// inverso.
//
// Si no caben todas las filas, se desplazan para que se
// vea el campo activo.
// ======================================================

const AJUSTES_ANCHO: u16 = MIN_SCREEN_WIDTH;

// Espacios entre el color de fondo y el del texto, en la
// misma fila.
const AJUSTES_SEPARACION_COLORES: usize = 8;
const AJUSTES_ALTO: u16 = MIN_SCREEN_HEIGHT - LINEA_SUPERIOR_ALTO - LINEA_INFERIOR_ALTO;

//
// Texto del final del panel, centrado: el tamaño actual
// de la terminal. Con 3 cifras en filas y columnas ocupa
// 60 columnas, y cabe de sobra en el panel (100).
//
fn ajustes_fin(area: Rect) -> String {
    format!(
        "Actualmente tu terminal está en {} filas por {} columnas.",
        area.height, area.width
    )
}

//
// Como campo_spans, pero el campo con el foco va entero
// en vídeo inverso; lo seleccionado, al revés, en vídeo
// normal para que se distinga.
//
fn campo_ajuste_spans(
    campo: &CampoTexto,
    ancho: usize,
    activo: bool,
) -> (Vec<Span<'static>>, usize) {

    let (spans, columna) = campo_spans(campo, ancho, activo);

    if !activo {
        return (spans, columna);
    }

    let invertidos = spans
        .into_iter()
        .map(|span| {
            if span.style.add_modifier.contains(Modifier::REVERSED) {
                span.not_reversed()
            } else {
                span.reversed()
            }
        })
        .collect();

    (invertidos, columna)
}

//
// Campo de Ajustes de `ancho` columnas justas (su largo
// máximo). Si el texto cabe entero, no se desplaza. Con
// el campo lleno y el cursor detrás del último carácter,
// el cursor se queda en la última posición del campo (no
// sobre el "]" de cierre).
//
fn campo_justo_spans(
    campo: &CampoTexto,
    ancho: usize,
    activo: bool,
) -> (Vec<Span<'static>>, usize) {

    if campo.texto.width() > ancho {
        return campo_ajuste_spans(campo, ancho, activo);
    }

    //
    // Con una columna más, la última es siempre relleno
    // (el texto cabe en `ancho`): se quita.
    //
    let (mut spans, columna) = campo_ajuste_spans(campo, ancho + 1, activo);

    while let Some(ultimo) = spans.last_mut() {
        let mut texto = ultimo.content.to_string();

        if texto.pop().is_some() {
            ultimo.content = texto.into();
            break;
        }

        spans.pop();
    }

    (spans, columna.min(ancho.saturating_sub(1)))
}

//
// Secciones del panel de Ajustes, separadas por una línea
// (con el título dentro, si tienen; ver
// titulo_seccion_ajuste):
//   0: descripción de la base de datos;
//   1 a 5: colores de los paneles Estructura, Notas,
//          Vista de la Nota, edición de notas y resto;
//   6: colores de las líneas superior e inferior;
//   7: anchos (Estructura y Notas y vista);
//   8: altos (Notas y Vista de la Nota);
//   9: tamaño del panel para editar la Nota.
//
fn seccion_ajuste(nombre: &str) -> u8 {
    use crate::database::{
        PARAM_ALTO_EDICION_NOTAS,
        PARAM_ANCHO_EDICION_NOTAS,
        PARAM_PANEL_ESTRUCTURA_ANCHO,
        PARAM_PANEL_NOTAS_ALTO,
        PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO,
        PARAM_PANEL_VISTA_NOTA_ALTO,
    };

    const COLORES: [(&str, u8); 6] = [
        ("PANEL_ESTRUCTURA_", 1),
        ("PANEL_NOTAS_", 2),
        ("PANEL_VISTA_NOTA_", 3),
        ("PANEL_EDICION_NOTA_", 4),
        ("PANEL_INFORMATIVO_", 5),
        ("LINEAS_SUP_INF_", 6),
    ];

    if es_color(nombre) {
        return COLORES
            .iter()
            .find(|(prefijo, _)| nombre.starts_with(prefijo))
            .map(|(_, seccion)| *seccion)
            .unwrap_or(6);
    }

    match nombre {
        PARAM_BD_DESCRIPCION => 0,
        PARAM_PANEL_ESTRUCTURA_ANCHO | PARAM_PANEL_NOTAS_VISTA_NOTA_ANCHO => 7,
        PARAM_PANEL_NOTAS_ALTO | PARAM_PANEL_VISTA_NOTA_ALTO => 8,
        PARAM_ANCHO_EDICION_NOTAS | PARAM_ALTO_EDICION_NOTAS => 9,
        _ => 10,
    }
}

//
// Línea de separación de `ancho` columnas con el título
// dentro, a la izquierda: "─────┤ título ├──────────".
//
fn separador_con_titulo(titulo: &str, ancho: usize) -> Line<'static> {
    let inicio = "─────┤ ";
    let fin = " ├";
    let titulo = recortar(titulo, ancho.saturating_sub(inicio.width() + fin.width()));
    let texto = format!("{}{}{}", inicio, titulo, fin);
    let resto = ancho.saturating_sub(texto.width());

    Line::from(format!("{}{}", texto, "─".repeat(resto)))
}

fn titulo_seccion_ajuste(seccion: u8) -> Option<&'static str> {
    match seccion {
        1 => Some("Panel de Estructura"),
        2 => Some("Panel de Notas"),
        3 => Some("Panel de Vista de la Nota"),
        4 => Some("Panel de edición de notas"),
        5 => Some("Resto de paneles"),
        6 => Some("Líneas superior e inferior"),
        7 => Some("Ancho de los paneles Estructura, Notas y Vista de la Nota"),
        8 => Some("Alto de los paneles Notas y Vista de la Nota"),
        9 => Some("Panel de edición de la nota"),
        _ => None,
    }
}

fn draw_ajustes(
    frame: &mut Frame,
    estilo: Style,
    ajustes: &mut Ajustes,
    con_cursor: bool,
) {
    let caja = centrar(frame.area(), AJUSTES_ANCHO, AJUSTES_ALTO);

    let bloque = Block::default()
        .title(" Ajustes / Preferencias ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(AYUDA_MARGEN_HORIZONTAL));

    //
    // `interior` (con los márgenes) es donde van los
    // campos. Las líneas de separación empiezan más a la
    // izquierda, a una columna del borde: el texto se
    // pinta con margen 1 y las demás filas llevan delante
    // lo que falta (`sangria`).
    //
    let interior = bloque.inner(caja);
    let bloque = bloque.padding(Padding::horizontal(1));
    let sangria = " ".repeat((AYUDA_MARGEN_HORIZONTAL - 1) as usize);
    let ancho = interior.width as usize;
    let ancho_separador = ancho + sangria.len();

    //
    // Filas de cada campo. La descripción de la base de
    // datos (es larga) va en tres: su texto, una en
    // blanco y el campo, a todo el ancho; y otra en
    // blanco debajo. El resto, en una sola fila.
    //
    let mut contenido: Vec<Line<'static>> = Vec::new();
    let mut filas_activo = (0, 0);
    let mut cursor = None;

    let separador = || Line::from("─".repeat(ancho_separador));
    let mut separadores = HashSet::new();
    let mut seccion_anterior = None;

    //
    // Fila del color de fondo de la sección (para poner al
    // lado, en la misma fila, el color del texto).
    //
    let mut fila_fondo: Option<(u8, usize)> = None;

    //
    // Filas de colores: al final se centran todas con el
    // mismo margen (el de la más ancha), para que los
    // campos queden alineados.
    //
    let mut filas_color = HashSet::new();

    for (indice, campo) in ajustes.campos.iter().enumerate() {
        let activo = indice == ajustes.activo;
        let color = es_color(&campo.nombre);
        let seccion = seccion_ajuste(&campo.nombre);

        //
        // Al cambiar de sección, una línea de separación con
        // una fila en blanco encima y otra debajo, y el
        // título de la sección (si tiene) con otra fila en
        // blanco. Dentro de una sección, los campos van
        // seguidos.
        //
        if seccion_anterior != Some(seccion) {

            //
            // La sección con título lo lleva dentro de su
            // línea de separación ("─────┤ título ├────"); la
            // de la descripción de la base de datos, que es
            // la primera, también, arriba del todo.
            //
            let titulo = if seccion == 0 {
                Some(campo.descripcion.as_str())
            } else {
                titulo_seccion_ajuste(seccion)
            };

            //
            // Encima de cada separación, menos la primera, dos
            // filas en blanco (más aire).
            //
            if seccion_anterior.is_some() {
                contenido.push(Line::default());
                contenido.push(Line::default());
            }

            match titulo {
                Some(titulo) => {
                    separadores.insert(contenido.len());
                    contenido.push(separador_con_titulo(titulo, ancho_separador));
                }
                None if seccion_anterior.is_some() => {
                    separadores.insert(contenido.len());
                    contenido.push(separador());
                }
                None => {}
            }

            if titulo.is_some() || seccion_anterior.is_some() {
                contenido.push(Line::default());
            }
        }

        seccion_anterior = Some(seccion);

        let mut primera = contenido.len();

        if campo.nombre == PARAM_BD_DESCRIPCION {
            let ancho_largo = ancho.saturating_sub(2);
            let (spans, columna) = campo_ajuste_spans(&campo.campo, ancho_largo, activo);

            contenido.push(linea_campo("[".to_string(), spans, "]".to_string()));

            if activo {
                cursor = Some((contenido.len() - 1, 1 + columna));
            }
        } else if color {

            //
            // Colores: delante solo "Color de fondo..." o
            // "Color del texto..." (el panel ya va en el
            // título de la sección) y detrás el campo
            // (AJUSTES_MAX_COLOR columnas). El del texto va en
            // la misma fila que el de fondo, a
            // AJUSTES_SEPARACION_COLORES espacios; la fila,
            // centrada en el panel.
            //
            let ancho_color = campo.campo.maximo();
            let (spans, columna) = campo_justo_spans(&campo.campo, ancho_color, activo);

            let es_fondo = campo.nombre.ends_with("_COLOR_FONDO");
            let etiqueta = if es_fondo {
                "Color de fondo"
            } else if campo.nombre.ends_with("_COLOR_TEXTO") {
                "Color del texto"
            } else {
                campo.descripcion.trim_end_matches('.')
            };

            let antes = format!("{}...[", etiqueta);
            let desplazamiento = Span::raw(antes.clone()).width();
            let mut linea = linea_campo(antes, spans, "]".to_string());

            match fila_fondo.filter(|(s, _)| *s == seccion && !es_fondo) {

                Some((_, fila)) => {
                    let usado = contenido[fila].width() + AJUSTES_SEPARACION_COLORES;
                    let mut spans = std::mem::take(&mut contenido[fila].spans);

                    spans.push(Span::raw(" ".repeat(AJUSTES_SEPARACION_COLORES)));
                    spans.append(&mut linea.spans);
                    contenido[fila] = Line::from(spans);

                    primera = fila;

                    if activo {
                        cursor = Some((fila, usado + desplazamiento + columna));
                    }
                }

                None => {
                    contenido.push(std::mem::take(&mut linea));
                    filas_color.insert(contenido.len() - 1);

                    if es_fondo {
                        fila_fondo = Some((seccion, contenido.len() - 1));
                    }

                    if activo {
                        cursor = Some((contenido.len() - 1, desplazamiento + columna));
                    }
                }
            }
        } else {

            //
            // Porcentajes y tamaños: también con el campo
            // delante, de su largo máximo (2 los
            // porcentajes y 3 los caracteres).
            //
            let ancho_numero = campo.campo.maximo();
            let (spans, columna) = campo_justo_spans(&campo.campo, ancho_numero, activo);

            //
            // En el tamaño del panel de edición, "de la nota"
            // ya va en el título de la sección: aquí solo
            // "Ancho / Alto del panel." y su mínimo (la
            // DESCRIPCION de la base de datos no cambia).
            //
            let etiqueta = match campo.nombre.as_str() {
                crate::database::PARAM_ANCHO_EDICION_NOTAS => format!(
                    "Ancho del panel (Mín. {} caracteres)",
                    crate::config::ANCHO_EDICION_NOTAS_MIN
                ),
                crate::database::PARAM_ALTO_EDICION_NOTAS => format!(
                    "Alto del panel (Mín. {} caracteres)",
                    crate::config::ALTO_EDICION_NOTAS_MIN
                ),
                _ => campo.descripcion.clone(),
            };

            let descripcion = recortar(
                &etiqueta,
                ancho.saturating_sub(ancho_numero + 3),
            );

            contenido.push(linea_campo(
                "[".to_string(),
                spans,
                format!("] {}", descripcion),
            ));

            if activo {
                cursor = Some((contenido.len() - 1, 1 + columna));
            }
        }

        if activo {
            filas_activo = (primera, contenido.len() - 1);
        }
    }

    let ancho_colores = filas_color
        .iter()
        .map(|fila| contenido[*fila].width())
        .max()
        .unwrap_or(0);
    let margen_colores = ancho.saturating_sub(ancho_colores) / 2;

    for fila in &filas_color {
        contenido[*fila].spans.insert(0, Span::raw(" ".repeat(margen_colores)));
    }

    if let Some((fila, columna)) = cursor.as_mut() {
        if filas_color.contains(fila) {
            *columna += margen_colores;
        }
    }

    //
    // Cierre: otra línea de separación, los botones
    // Exportar e Importar y el texto final, centrados,
    // entre filas en blanco. Con el foco en el último
    // campo o en un botón, se ve hasta el final.
    //
    contenido.push(Line::default());
    contenido.push(Line::default());
    separadores.insert(contenido.len());
    contenido.push(separador());
    contenido.push(Line::default());

    let boton = ajustes.boton_activo();
    let fila_botones = contenido.len();

    contenido.push(
        Line::from(vec![
            boton_texto("Exportar", boton == Some(BotonAjustes::Exportar)),
            Span::raw(BOTONES_SEPARACION),
            boton_texto("Importar", boton == Some(BotonAjustes::Importar)),
        ])
        .centered(),
    );

    contenido.push(Line::default());
    contenido.push(Line::from(ajustes_fin(frame.area())).centered());
    contenido.push(Line::default());

    if boton.is_some() {
        filas_activo = (fila_botones, contenido.len() - 1);
    } else if ajustes.activo + 1 == ajustes.campos.len() {
        filas_activo.1 = contenido.len() - 1;
    }

    //
    // Una fila en blanco arriba y otra abajo; en medio,
    // las filas que quepan, con el campo activo a la
    // vista (desplazamiento en filas).
    //
    let filas = (interior.height as usize).saturating_sub(2).max(1);
    let total = contenido.len();

    //
    // Tras mover la rueda del ratón no se sigue al campo
    // activo hasta la siguiente tecla.
    //
    if !ajustes.seguir_activo {
    } else if filas_activo.0 < ajustes.desplazamiento {
        ajustes.desplazamiento = filas_activo.0;
    } else if filas_activo.1 >= ajustes.desplazamiento + filas {
        ajustes.desplazamiento = filas_activo.1 + 1 - filas;
    }

    ajustes.desplazamiento = ajustes.desplazamiento.min(total.saturating_sub(filas));

    let mut lineas = vec![Line::default()];
    lineas.extend(
        contenido
            .into_iter()
            .enumerate()
            .skip(ajustes.desplazamiento)
            .take(filas)
            .map(|(fila, linea)| {
                //
                // Las separaciones y el texto final
                // (centrado) van tal cual; el resto, con la
                // sangría.
                //
                if separadores.contains(&fila) || linea.alignment.is_some() {
                    linea
                } else {
                    let mut spans = vec![Span::raw(sangria.clone())];
                    spans.extend(linea.spans);
                    Line::from(spans)
                }
            }),
    );

    let cursor = cursor
        .filter(|(fila, _)| *fila >= ajustes.desplazamiento && *fila < ajustes.desplazamiento + filas)
        .map(|(fila, columna)| (fila - ajustes.desplazamiento + 1, columna));

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );

    //
    // Si no caben todas las filas, barra de scroll en el
    // margen derecho.
    //
    if total > filas {
        let mut estado_barra = ScrollbarState::new(total.saturating_sub(filas) + 1)
            .position(ajustes.desplazamiento);

        let hueco = Rect {
            x: interior.right() + 1,
            y: interior.y + 1,
            width: 1,
            height: filas as u16,
        };

        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("█")
                .track_style(Style::new().dark_gray())
                .thumb_style(Style::new().dark_gray()),
            hueco,
            &mut estado_barra,
        );
    }

    //
    // Con el selector de colores abierto, encima y sin
    // cursor.
    //
    if let Some(posicion) = ajustes.selector_color {
        draw_selector_color(frame, estilo, posicion);
        return;
    }

    //
    // Panel del botón Exportar, encima (con su propio
    // cursor). El de Importar es el selector de ficheros
    // (draw_selector_bd).
    //
    if let Some(dialogo) = &ajustes.exportar {
        draw_exportar_ajustes(frame, estilo, dialogo);
        return;
    }

    if let Some((fila, columna)) = cursor.filter(|_| con_cursor) {
        frame.set_cursor_position(Position::new(
            interior.x + columna as u16,
            interior.y + fila as u16,
        ));
    }
}

// ======================================================
// Panel "Exportar ajustes" (botón Exportar de Ajustes):
// como "Nueva base de datos", con el nombre del fichero
// (la extensión se añade sola):
//
//   (una línea en blanco)
//   Nombre  [notas                                 ] .sanConfig.json
//   (una línea en blanco)
//   Exportar en "/home/usuario/san"   (centrado)
//   (una línea en blanco)
//
// Enter exporta y Esc vuelve (en la línea inferior).
// ======================================================

const EXPORTAR_ETIQUETA: &str = "Nombre  ";
const EXPORTAR_ANCHO_NOMBRE: usize = 40;
const EXPORTAR_FILA_NOMBRE: u16 = 1;

fn draw_exportar_ajustes(
    frame: &mut Frame,
    estilo: Style,
    dialogo: &ExportarAjustes,
) {
    draw_exportar(frame, estilo, " Exportar ajustes ", &dialogo.nombre, AJUSTES_EXTENSION);
}

//
// Panel "Exportar rama" (Ctrl + e en Estructura): el
// mismo que "Exportar ajustes", con la extensión
// .san.json.
//
fn draw_exportar_rama(
    frame: &mut Frame,
    estilo: Style,
    dialogo: &ExportarRama,
) {
    let titulo = format!(" Exportar rama '{}' ", dialogo.rama);
    draw_exportar(frame, estilo, &titulo, &dialogo.nombre, RAMA_EXTENSION);
}

fn draw_exportar(
    frame: &mut Frame,
    estilo: Style,
    titulo: &str,
    nombre: &CampoTexto,
    extension: &str,
) {
    let (nombre_spans, cursor) = campo_spans(nombre, EXPORTAR_ANCHO_NOMBRE, true);

    let extension = format!("] {}", extension);
    let ancho = EXPORTAR_ETIQUETA.width() + 1 + EXPORTAR_ANCHO_NOMBRE + extension.width();

    //
    // La carpeta donde se guarda, entre comillas (si no
    // cabe, recortada).
    //
    let carpeta = format!("Exportar en \"{}\"", obtener_ruta_san().display());

    let lineas = vec![
        Line::default(),
        linea_campo(format!("{}[", EXPORTAR_ETIQUETA), nombre_spans, extension),
        Line::default(),
        Line::from(recortar(&carpeta, ancho)).centered(),
        Line::default(),
    ];

    let caja = centrar(
        frame.area(),
        ancho as u16 + 2 * AYUDA_MARGEN_HORIZONTAL + 2,
        lineas.len() as u16 + 2,
    );

    let bloque = Block::default()
        .title(recortar(titulo, ancho + 2 * AYUDA_MARGEN_HORIZONTAL as usize))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(AYUDA_MARGEN_HORIZONTAL));

    let interior = bloque.inner(caja);

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );

    frame.set_cursor_position(Position::new(
        interior.x + EXPORTAR_ETIQUETA.width() as u16 + 1 + cursor as u16,
        interior.y + EXPORTAR_FILA_NOMBRE,
    ));
}

// ======================================================
// Selector de colores (Enter en un color de Ajustes):
// centrado, con los COLORES_SELECTOR en dos columnas, cada
// uno con una muestra delante y el elegido en vídeo
// inverso:
//
//   ╭─ Colores ──────────────────────────────╮
//   │                                        │
//   │   ████ Black          ████ DarkGray    │
//   │   ████ Red            ████ LightRed    │
//   │   ...                                  │
//   │                                        │
//   ╰────────────────────────────────────────╯
// ======================================================

// Muestra del color y separación hasta el nombre.
const SELECTOR_MUESTRA: &str = "████";

fn draw_selector_color(
    frame: &mut Frame,
    estilo: Style,
    elegido: usize,
) {
    let ancho_nombre = AJUSTES_MAX_COLOR;
    let ancho_celda = SELECTOR_MUESTRA.width() + 1 + ancho_nombre + 2;
    let separacion = 4;
    let margen = 3;

    let ancho = (margen * 2
        + ancho_celda * COLUMNAS_SELECTOR
        + separacion * (COLUMNAS_SELECTOR - 1)
        + 2) as u16;

    let filas = COLORES_SELECTOR.len().div_ceil(COLUMNAS_SELECTOR);
    let alto = (filas + 4) as u16;

    let caja = centrar(frame.area(), ancho, alto);

    let bloque = Block::default()
        .title(" Colores ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(estilo);

    let mut lineas = vec![Line::default()];

    for fila in 0..filas {
        let mut spans = vec![Span::raw(" ".repeat(margen))];

        for columna in 0..COLUMNAS_SELECTOR {
            let posicion = fila * COLUMNAS_SELECTOR + columna;

            let Some(nombre) = COLORES_SELECTOR.get(posicion) else {
                continue;
            };

            if columna > 0 {
                spans.push(Span::raw(" ".repeat(separacion)));
            }

            let color = Color::from_str(nombre).unwrap_or(Color::Reset);

            spans.push(Span::styled(SELECTOR_MUESTRA, Style::new().fg(color)));
            spans.push(Span::raw(" "));

            let texto = format!(" {:<ancho$} ", nombre, ancho = ancho_nombre);

            if posicion == elegido {
                spans.push(Span::styled(texto, Style::new().add_modifier(Modifier::REVERSED)));
            } else {
                spans.push(Span::raw(texto));
            }
        }

        lineas.push(Line::from(spans));
    }

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );
}

// ======================================================
// Panel "Nueva nota" (Ins en Notas): borde doble (tiene
// el foco), centrado, de ANCHO_EDICION_NOTAS x
// ALTO_EDICION_NOTAS (o la pantalla, si es menor), con
// los colores PANEL_EDICION_NOTA_* de TB_PREFERENCIAS:
//
//   ║ Título [                                       ] ║
//   ╟── Nota ────────────────────────────────────────────╢
//   ║│ Texto de la nota...                              ║
//
// La línea de "Nota" es sencilla y se une al borde doble
// por los dos lados (╟ y ╢). El texto deja a la izquierda
// dos columnas para la barra de scroll (que se dibuja
// solo si el texto no cabe) y llega hasta el borde
// derecho sin pisarlo.
// ======================================================

const NUEVA_NOTA_ETIQUETA: &str = "Título ";
const NUEVA_NOTA_FILA_TITULO: u16 = 0;

// ======================================================
// Texto de un AreaTexto (el de la nota) en `zona_texto`,
// con la selección en vídeo inverso y, si no cabe, la
// barra de scroll en `zona_barra`. Devuelve la posición
// del cursor en pantalla si está a la vista. La usan el
// editor de la nota y "Vista de la Nota" (solo lectura).
// ======================================================

fn dibujar_area_texto(
    frame: &mut Frame,
    area: &mut AreaTexto,
    zona_texto: Rect,
    zona_barra: Rect,
    estilo: Style,
) -> Option<Position> {
    area.ancho = (zona_texto.width as usize).max(1);
    area.alto = (zona_texto.height as usize).max(1);

    let filas = area.filas(area.ancho);
    let (fila_cursor, columna_cursor) = area.posicion_cursor(&filas);

    //
    // Si el cursor queda al principio de una fila extra
    // (tras una fila llena), cuenta como una fila más.
    //
    let total_filas = filas.len().max(fila_cursor + 1);

    //
    // Tras mover la rueda del ratón no se sigue al cursor
    // hasta la siguiente tecla; el texto no pasa del final.
    //
    if area.seguir_cursor {
        area.ajustar_desplazamiento(fila_cursor);
    }

    area.desplazamiento = area.desplazamiento.min(total_filas.saturating_sub(area.alto));

    let cursor_visible = fila_cursor >= area.desplazamiento
        && fila_cursor < area.desplazamiento + area.alto;

    //
    // El texto seleccionado se ve en vídeo inverso.
    //
    let seleccion = area.seleccion();

    let lineas_texto: Vec<Line> = filas
        .iter()
        .skip(area.desplazamiento)
        .take(area.alto)
        .map(|fila| {
            let caracteres: Vec<char> = area.lineas[fila.linea]
                .chars()
                .skip(fila.inicio)
                .take(fila.fin - fila.inicio)
                .collect();

            let Some((desde, hasta)) = seleccion else {
                return Line::from(caracteres.into_iter().collect::<String>());
            };

            //
            // Parte de la fila dentro de la selección.
            //
            let dentro = |columna: usize| {
                let posicion = (fila.linea, fila.inicio + columna);
                desde <= posicion && posicion < hasta
            };

            let mut spans = Vec::new();
            let mut tramo = String::new();
            let mut tramo_dentro = false;

            for (i, c) in caracteres.iter().enumerate() {
                if dentro(i) != tramo_dentro && !tramo.is_empty() {
                    spans.push(tramo_seleccion(std::mem::take(&mut tramo), tramo_dentro));
                }

                tramo_dentro = dentro(i);
                tramo.push(*c);
            }

            if !tramo.is_empty() {
                spans.push(tramo_seleccion(tramo, tramo_dentro));
            }

            //
            // Un salto de línea seleccionado se marca con un
            // espacio al final de la fila.
            //
            let es_ultima = fila.fin == area.lineas[fila.linea].chars().count();

            if es_ultima && dentro(caracteres.len()) {
                spans.push(Span::styled(" ", Style::new().reversed()));
            }

            Line::from(spans)
        })
        .collect();

    if zona_texto.width > 0 && zona_texto.height > 0 {
        frame.render_widget(
            Paragraph::new(lineas_texto).style(estilo),
            zona_texto,
        );
    }

    if total_filas > area.alto && zona_texto.height > 0 {
        let mut estado_barra = ScrollbarState::new(total_filas)
            .viewport_content_length(area.alto)
            .position(fila_cursor);

        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalLeft)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("█")
                .track_style(Style::new().dark_gray())
                .thumb_style(Style::new().dark_gray()),
            zona_barra,
            &mut estado_barra,
        );
    }

    (zona_texto.height > 0 && cursor_visible).then(|| {
        Position::new(
            zona_texto.x + columna_cursor as u16,
            zona_texto.y + (fila_cursor - area.desplazamiento) as u16,
        )
    })
}

fn draw_nueva_nota(
    frame: &mut Frame,
    estilo: Style,
    tamano: crate::database::EdicionNotas,
    dialogo: &mut NuevaNota,
) {
    let caja = centrar(frame.area(), tamano.ancho, tamano.alto);

    let bloque = Block::default()
        .title(titulo_panel_nota(dialogo.id_nota.is_some()))
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .padding(Padding::horizontal(1))
        .style(estilo);

    let interior = bloque.inner(caja);
    let ancho = interior.width as usize;

    //
    // El campo ocupa el resto de la línea, entre [ y ].
    //
    let ancho_titulo = ancho
        .saturating_sub(NUEVA_NOTA_ETIQUETA.width() + 2);

    let (titulo_spans, cursor_titulo) = campo_spans(
        &dialogo.titulo,
        ancho_titulo,
        dialogo.campo == CampoNota::Titulo,
    );

    let lineas = vec![
        linea_campo(
            format!("{}[", NUEVA_NOTA_ETIQUETA),
            titulo_spans,
            "]".to_string(),
        ),
    ];

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );

    //
    // Línea "Nota" justo debajo del título, de borde a
    // borde (encima de las dos columnas del borde).
    //
    if caja.width >= 2 && interior.height >= 2 {
        let cabecera = "╟── Nota ";

        let separador = format!(
            "{}{}╢",
            cabecera,
            "─".repeat((caja.width as usize).saturating_sub(cabecera.width() + 1)),
        );

        frame.render_widget(
            Paragraph::new(separador).style(estilo),
            Rect {
                x: caja.x,
                y: interior.y + NUEVA_NOTA_FILA_TITULO + 1,
                width: caja.width,
                height: 1,
            },
        );
    }

    //
    // Zona del texto: debajo de la línea "Nota", entre la
    // columna de la barra (+ una de separación) y el borde
    // derecho.
    //
    let zona_texto = Rect {
        x: caja.x + 3,
        y: caja.y + 3,
        width: caja.width.saturating_sub(4),
        height: caja.height.saturating_sub(4),
    };

    let cursor_texto = dibujar_area_texto(
        frame,
        &mut dialogo.texto,
        zona_texto,
        Rect {
            x: caja.x + 1,
            ..zona_texto
        },
        estilo,
    );

    match dialogo.campo {
        CampoNota::Titulo => {
            frame.set_cursor_position(Position::new(
                interior.x + NUEVA_NOTA_ETIQUETA.width() as u16 + 1 + cursor_titulo as u16,
                interior.y + NUEVA_NOTA_FILA_TITULO,
            ));
        }

        CampoNota::Texto => {
            if let Some(posicion) = cursor_texto {
                frame.set_cursor_position(posicion);
            }
        }
    }
}

// ======================================================
// Panel "¿Descartar los cambios?" (Esc en "Nueva nota"
// con algo escrito): borde redondeado, centrado, encima
// de la nota, con los botones SÍ y NO (empieza en NO).
//
//   (dos líneas en blanco)
//   ¿Descartar los cambios?
//   (dos líneas en blanco)
//        SÍ      [ NO ]
//   (una línea en blanco)
// ======================================================

const DESCARTAR_ANCHO: usize = 33;

fn draw_descartar_cambios(
    frame: &mut Frame,
    estilo: Style,
    si: bool,
    editando: bool,
) {
    let botones = Line::from(vec![
        boton_texto("SÍ", si),
        //
        // Una columna más para que los botones queden
        // centrados igual que la pregunta.
        //
        Span::raw(format!("{} ", BOTONES_SEPARACION)),
        boton_texto("NO", !si),
    ])
    .centered();

    let lineas = vec![
        Line::default(),
        Line::default(),
        Line::from("¿Descartar los cambios?").centered(),
        Line::default(),
        Line::default(),
        botones,
        Line::default(),
    ];

    let caja = centrar(
        frame.area(),
        DESCARTAR_ANCHO as u16 + 2 * AYUDA_MARGEN_HORIZONTAL + 2,
        lineas.len() as u16 + 2,
    );

    let bloque = Block::default()
        .title(titulo_panel_nota(editando))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(AYUDA_MARGEN_HORIZONTAL));

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );
}

// Título del panel de edición: nota nueva o existente.
fn titulo_panel_nota(editando: bool) -> &'static str {
    if editando { " Editar nota " } else { " Nueva nota " }
}

fn tramo_seleccion(texto: String, seleccionado: bool) -> Span<'static> {
    if seleccionado {
        Span::styled(texto, Style::new().reversed())
    } else {
        Span::raw(texto)
    }
}

// ======================================================
// Selector de base de datos (al arrancar con varios
// .db, o con Ctrl + o): panel con borde redondeado,
// centrado:
//
//   (una línea en blanco)
//     Fichero                    Últ. actualización   (en negrita)
//     ──────────────────────────────────────────────   (separador)
//   > notas.db                     14.11.2026 16:20 <  <- el seleccionado
//     prueba.db                    11.11.2026 19:53       lleva "> " y " <"
//                                     (a la izquierda, la barra de scroll)
//   (una línea en blanco)
//  ╭ Descripción de la BB.DD. ─────────────────────╮   (recuadro de la
//  │        Pruebas de Simple Arbol de Notas       │    descripción)
//  ╰───────────────────────────────────────────────╯
//   (una línea en blanco)
//   (↑ ↓) Para elegir | (Enter) Para abrir | (Esc) Para volver  (centrada)
//
// La fecha es ULTIMA_ACTUALIZACION_DB ("--" si no se
// puede leer); si el nombre no cabe se recorta con "…"
// sin tapar la fecha. La descripción es la del .db
// seleccionado ("—" si no se puede leer), a la
// izquierda y recortada con "…" si no cabe. Si hay
// muchos ficheros la lista se desplaza (como mucho
// SELECTOR_BD_MAX_FILAS a la vista).
// ======================================================

const SELECTOR_BD_ANCHO_MINIMO: usize = 77;
const SELECTOR_BD_MAX_FILAS: usize = 10;
const SELECTOR_BD_TITULO_DESCRIPCION: &str = " Descripción de la BB.DD. ";

//
// Columnas que el recuadro de la descripción sobresale,
// a cada lado, del separador de los títulos (quedan 2
// espacios hasta el borde de la ventana).
//
const SELECTOR_BD_RECUADRO_EXTRA: u16 = 3;
const SELECTOR_BD_MARCA: &str = "> ";
const SELECTOR_BD_MARCA_FINAL: &str = " <";
const SELECTOR_BD_TITULO_FICHERO: &str = "Fichero";
const SELECTOR_BD_TITULO_FECHA: &str = "Últ. actualización";

//
// Al importar ajustes: la fecha del fichero (cuándo se
// exportó; no más ancho que SELECTOR_BD_TITULO_FECHA, que
// fija la columna) y la carpeta donde está.
//
const SELECTOR_AJUSTES_TITULO_FECHA: &str = "Fecha del fichero";
const SELECTOR_AJUSTES_TITULO_RUTA: &str = " Ruta ";
const SELECTOR_BD_SEPARADOR_TITULOS: &str = "─";

//
// Columnas fijas de cada línea: marca, separación entre
// nombre y fecha, la fecha (tan ancha como su título) y
// la marca final.
//
const SELECTOR_BD_HUECO: usize = 2;

fn ancho_fijo_selector_bd() -> usize {
    SELECTOR_BD_MARCA.width()
        + SELECTOR_BD_HUECO
        + SELECTOR_BD_TITULO_FECHA.width()
        + SELECTOR_BD_MARCA_FINAL.width()
}

//
// Una línea del selector: `marca` + nombre (recortado y
// completado con espacios hasta `ancho_nombre`) + hueco
// + fecha alineada a la derecha + `marca_final`.
//
fn linea_selector_bd(
    marca: &str,
    nombre: &str,
    ancho_nombre: usize,
    fecha: &str,
    marca_final: &str,
) -> String {
    let nombre = recortar(nombre, ancho_nombre);
    let relleno = ancho_nombre.saturating_sub(nombre.width());
    let ancho_fecha = SELECTOR_BD_TITULO_FECHA.width();

    format!(
        "{}{}{}{}{:>ancho_fecha$}{}",
        marca,
        nombre,
        " ".repeat(relleno),
        " ".repeat(SELECTOR_BD_HUECO),
        fecha,
        marca_final,
    )
}

//
// Textos del selector según su uso: abrir una base de
// datos, importar ajustes (los .sanConfig.json) o
// importar una rama (los .san.json), estos dos con la
// fecha del fichero y su ruta en el recuadro.
//
struct TextosSelector {
    titulo: &'static str,
    fecha: &'static str,
    recuadro: &'static str,
    enter: &'static str,
    //
    // Recuadro si no hay ficheros (al abrir, no pasa:
    // entonces no se abre el selector).
    //
    vacio: String,
}

fn textos_selector(uso: UsoSelector) -> TextosSelector {
    match uso {
        UsoSelector::AbrirBd => TextosSelector {
            titulo: " Abrir base de datos ",
            fecha: SELECTOR_BD_TITULO_FECHA,
            recuadro: SELECTOR_BD_TITULO_DESCRIPCION,
            enter: "Para abrir",
            vacio: String::new(),
        },
        UsoSelector::ImportarAjustes => TextosSelector {
            titulo: " Importar ajustes ",
            fecha: SELECTOR_AJUSTES_TITULO_FECHA,
            recuadro: SELECTOR_AJUSTES_TITULO_RUTA,
            enter: "Para importar",
            vacio: format!("No hay ningún fichero {} en la carpeta actual.", AJUSTES_EXTENSION),
        },
        UsoSelector::ImportarRama(_) => TextosSelector {
            titulo: " Importar rama ",
            fecha: SELECTOR_AJUSTES_TITULO_FECHA,
            recuadro: SELECTOR_AJUSTES_TITULO_RUTA,
            enter: "Para importar",
            vacio: format!("No hay ningún fichero {} en la carpeta actual.", RAMA_EXTENSION),
        },
    }
}

fn draw_selector_bd(
    frame: &mut Frame,
    estilo: Style,
    selector: &mut SelectorBd,
) {
    let textos = textos_selector(selector.uso);

    let ficheros: Vec<String> = selector
        .bases
        .iter()
        .map(|bd| bd.fichero.clone())
        .collect();

    //
    // Sin ficheros (solo al importar), el recuadro lo dice.
    //
    let descripcion = if selector.bases.is_empty() {
        textos.vacio.clone()
    } else {
        selector
            .estado
            .selected()
            .and_then(|posicion| selector.bases.get(posicion))
            .and_then(|bd| bd.descripcion.clone())
            .unwrap_or_else(|| "—".to_string())
    };

    //
    // Ayuda con el mismo formato que la línea inferior
    // (sin ficheros, solo se puede volver).
    //
    let mut spans = Vec::new();

    if !selector.bases.is_empty() {
        spans.extend(atajo_inferior("↑ ↓", "Para elegir"));
        spans.push(Span::raw(SEPARADOR));
        spans.extend(atajo_inferior("Enter", textos.enter));
        spans.push(Span::raw(SEPARADOR));
    }

    spans.extend(atajo_inferior("Esc", "Para volver"));

    let ayuda = Line::from(spans).centered();

    //
    // Ancho: el mayor de los textos (todas las
    // descripciones, para que no cambie al moverse), sin
    // salirse de la pantalla.
    //
    let ancho_maximo = frame
        .area()
        .width
        .saturating_sub(2 * AYUDA_MARGEN_HORIZONTAL + 2) as usize;

    let ancho = ficheros
        .iter()
        .map(|f| f.width() + ancho_fijo_selector_bd())
        .chain(
            selector
                .bases
                .iter()
                .map(|bd| bd.descripcion.as_deref().unwrap_or(""))
                .chain([textos.vacio.as_str()])
                .map(|descripcion| {
            //
            // Recuadro: borde y espacio a cada lado, menos
            // lo que sobresale por los lados.
            //
            (descripcion.width() + 4
                + SELECTOR_BD_MARCA.width()
                + SELECTOR_BD_MARCA_FINAL.width())
                .saturating_sub(2 * SELECTOR_BD_RECUADRO_EXTRA as usize)
        }))
        .max()
        .unwrap_or(0)
        .max(ayuda.width())
        .max(SELECTOR_BD_ANCHO_MINIMO)
        .min(ancho_maximo);

    //
    // Filas de la lista: las que quepan en la pantalla
    // (alto - 9 líneas fijas - 2 bordes), como mucho
    // SELECTOR_BD_MAX_FILAS; el resto se desplaza.
    //
    let filas_disponibles = (frame.area().height as usize).saturating_sub(11).max(1);

    let filas_lista = ficheros
        .len()
        .clamp(1, SELECTOR_BD_MAX_FILAS.min(filas_disponibles)) as u16;

    selector.filas = filas_lista as usize;

    //
    // Alto interior: 1 + títulos + separador de títulos +
    // lista + 1 + separador + descripción + separador +
    // 1 + ayuda.
    //
    let alto = 1 + 1 + 1 + filas_lista + 1 + 1 + 1 + 1 + 1 + 1;

    let caja = centrar(
        frame.area(),
        ancho as u16 + 2 * AYUDA_MARGEN_HORIZONTAL + 2,
        alto + 2,
    );

    let bloque = Block::default()
        .title(textos.titulo)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(AYUDA_MARGEN_HORIZONTAL));

    let interior = bloque.inner(caja);

    limpiar_hueco(frame, caja, estilo);
    frame.render_widget(bloque, caja);

    let zonas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1), // 1: títulos
            Constraint::Length(1), // 2: separador de títulos
            Constraint::Length(filas_lista), // 3: lista
            Constraint::Length(1),
            Constraint::Length(1), // 5: separador
            Constraint::Length(1), // 6: descripción
            Constraint::Length(1), // 7: separador
            Constraint::Length(1),
            Constraint::Length(1), // 9: ayuda
            Constraint::Fill(1),
        ])
        .split(interior);

    let ancho_nombre = ancho.saturating_sub(ancho_fijo_selector_bd());

    //
    // Títulos de las columnas, fijos aunque la lista se
    // desplace.
    //
    frame.render_widget(
        Paragraph::new(linea_selector_bd(
            &" ".repeat(SELECTOR_BD_MARCA.width()),
            SELECTOR_BD_TITULO_FICHERO,
            ancho_nombre,
            textos.fecha,
            "",
        ))
        .style(Style::new().bold()),
        zonas[1],
    );

    //
    // Separador debajo de los títulos y recuadro de la
    // descripción: desde la "F" de "Fichero" hasta la
    // última letra de "Últ. actualización".
    //
    let inicio_titulos = SELECTOR_BD_MARCA.width() as u16;
    let ancho_titulos = ancho_nombre + SELECTOR_BD_HUECO + SELECTOR_BD_TITULO_FECHA.width();

    frame.render_widget(
        Paragraph::new(SELECTOR_BD_SEPARADOR_TITULOS.repeat(ancho_titulos)),
        Rect {
            x: zonas[2].x + inicio_titulos,
            width: zonas[2].width.saturating_sub(inicio_titulos),
            ..zonas[2]
        },
    );

    //
    // Sin vídeo inverso: el seleccionado lleva "> "
    // delante y " <" detrás; el resto, el mismo hueco en
    // blanco.
    //
    let seleccionado = selector.estado.selected();

    let items: Vec<ListItem> = ficheros
        .iter()
        .zip(&selector.bases)
        .enumerate()
        .map(|(posicion, (fichero, bd))| {
            let (marca, marca_final) = if seleccionado == Some(posicion) {
                (SELECTOR_BD_MARCA.to_string(), SELECTOR_BD_MARCA_FINAL.to_string())
            } else {
                (
                    " ".repeat(SELECTOR_BD_MARCA.width()),
                    " ".repeat(SELECTOR_BD_MARCA_FINAL.width()),
                )
            };

            ListItem::new(linea_selector_bd(
                &marca,
                fichero,
                ancho_nombre,
                bd.actualizada.as_deref().unwrap_or(SIN_FECHA),
                &marca_final,
            ))
        })
        .collect();

    frame.render_stateful_widget(
        List::new(items),
        zonas[3],
        &mut selector.estado,
    );

    //
    // Barra de scroll a la izquierda, siempre visible: en
    // el margen, separada del "> " por una columna y solo
    // a lo alto de la lista. Si caben todos los ficheros, el
    // bloque ocupa toda la pista.
    //
    let zona_barra = Rect {
        x: zonas[3].x.saturating_sub(2),
        width: 1,
        ..zonas[3]
    };

    let estilo_barra = Style::new().dark_gray();

    if ficheros.len() <= filas_lista as usize {
        let bloque_barra: Vec<Line> = (0..zona_barra.height)
            .map(|_| Line::from("█"))
            .collect();

        frame.render_widget(
            Paragraph::new(bloque_barra).style(estilo_barra),
            zona_barra,
        );
    } else {
        let mut estado_barra = ScrollbarState::new(ficheros.len())
            .viewport_content_length(filas_lista as usize)
            .position(selector.estado.selected().unwrap_or(0));

        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalLeft)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("█")
                .track_style(estilo_barra)
                .thumb_style(estilo_barra),
            zona_barra,
            &mut estado_barra,
        );
    }

    //
    // Descripción del .db seleccionado, dentro de un
    // recuadro de esquinas redondeadas (filas 5 a 7)
    // titulado como los paneles, centrada y con al menos
    // un espacio a cada lado; si no cabe, se recorta con
    // "…". El recuadro sobresale SELECTOR_BD_RECUADRO_EXTRA
    // columnas a cada lado del separador de los títulos.
    //
    let recuadro = Rect {
        x: (zonas[5].x + inicio_titulos).saturating_sub(SELECTOR_BD_RECUADRO_EXTRA),
        y: zonas[5].y,
        width: ancho_titulos as u16 + 2 * SELECTOR_BD_RECUADRO_EXTRA,
        height: 3,
    }
    .intersection(caja);

    let ancho_descripcion = (recuadro.width as usize).saturating_sub(4);

    frame.render_widget(
        Paragraph::new(recortar(&descripcion, ancho_descripcion))
        .alignment(Alignment::Center)
        .block(
            Block::default()
                .title(textos.recuadro)
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .padding(Padding::horizontal(1)),
        ),
        recuadro,
    );

    frame.render_widget(
        Paragraph::new(ayuda),
        zonas[9],
    );
}

// ======================================================
// Aviso "No es una base de datos de SAN": como la
// ventana "Eliminar rama", con el nombre del fichero, el
// motivo y un único botón ACEPTAR.
//
//   (tres líneas en blanco)
//     🚨 No es una base de datos de SAN 🚨
//   (una línea en blanco)
//             'otra.db'
//   (una línea en blanco)
//     falta la tabla 'TB_ARBOL'
//   (tres líneas en blanco)
//            > ACEPTAR <
//   (una línea en blanco)
// ======================================================

fn draw_aviso_bd(
    frame: &mut Frame,
    estilo: Style,
    aviso: &AvisoBd,
) {
    let pregunta = Line::from(format!(
        "{0} No es una base de datos de SAN {0}",
        ICONO_ELIMINAR_RAMA,
    ))
    .centered();

    let nombre = Line::from(format!(
        "'{}'",
        recortar(&aviso.nombre, ELIMINAR_RAMA_ANCHO_MAXIMO - 2)
    ))
    .centered();

    let motivo = Line::from(
        recortar(&aviso.motivo, ELIMINAR_RAMA_ANCHO_MAXIMO)
    )
    .centered();

    let boton = Line::from(boton_texto("ACEPTAR", true)).centered();

    let mut ancho = pregunta
        .width()
        .max(nombre.width())
        .max(motivo.width())
        .max(ELIMINAR_RAMA_ANCHO_MINIMO);

    //
    // Misma paridad que la pregunta para que quede
    // exactamente centrada.
    //
    if (ancho - pregunta.width()) % 2 != 0 {
        ancho += 1;
    }

    let lineas = vec![
        Line::default(),
        Line::default(),
        Line::default(),
        pregunta,
        Line::default(),
        nombre,
        Line::default(),
        motivo,
        Line::default(),
        Line::default(),
        Line::default(),
        boton,
        Line::default(),
    ];

    let margen = AYUDA_MARGEN_HORIZONTAL + ELIMINAR_RAMA_MARGEN_EXTRA;

    let caja = centrar(
        frame.area(),
        ancho as u16 + 2 * margen + 2,
        lineas.len() as u16 + 2,
    );

    let bloque = Block::default()
        .title(" Abrir base de datos ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(margen));

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );
}

// ======================================================
// Aviso de datos huérfanos: al cargar el árbol se han
// movido notas o ramas huérfanas a 'Eliminadas'. Con el
// estilo de la ayuda (borde doble y título a la
// izquierda) y un único botón ACEPTAR. Las líneas de
// recuento solo salen si son mayores que 0.
//
//   (tres líneas en blanco)
//     ⚠️ Hay ramas y/o notas huérfanas ⚠️
//   (una línea en blanco)
//             'notas.db'
//   (una línea en blanco)
//         Notas huérfanas:  3
//         Ramas huérfanas:  1
//   (una línea en blanco)
//     No pertenecían a ninguna rama válida y se han
//     movido a 'Eliminadas', con todo su contenido.
//   (tres líneas en blanco)
//            > ACEPTAR <
//   (una línea en blanco)
// ======================================================

fn draw_aviso_huerfanas(
    frame: &mut Frame,
    estilo: Style,
    aviso: &AvisoHuerfanas,
) {
    let titulo = Line::from(format!(
        "{0} Hay ramas y/o notas huérfanas {0}",
        ICONO_WARNING,
    ))
    .centered();

    let nombre = Line::from(format!(
        "'{}'",
        recortar(&aviso.nombre, ELIMINAR_RAMA_ANCHO_MAXIMO - 2)
    ))
    .centered();

    //
    // Los recuentos con la misma anchura para que queden
    // alineados entre sí.
    //
    let cifras = aviso.notas.max(aviso.ramas).to_string().len();

    let mut recuentos = Vec::new();

    if aviso.notas > 0 {
        recuentos.push(format!("Notas huérfanas:  {:>1$}", aviso.notas, cifras));
    }

    if aviso.ramas > 0 {
        recuentos.push(format!("Ramas huérfanas:  {:>1$}", aviso.ramas, cifras));
    }

    let explicacion = [
        "No pertenecían a ninguna rama válida y se han",
        "movido a 'Eliminadas', con todo su contenido.",
    ];

    let boton = Line::from(boton_texto("ACEPTAR", true)).centered();

    let mut ancho = titulo
        .width()
        .max(nombre.width())
        .max(explicacion.iter().map(|linea| linea.width()).max().unwrap_or(0))
        .max(ELIMINAR_RAMA_ANCHO_MINIMO);

    //
    // Misma paridad que el título para que quede
    // exactamente centrado.
    //
    if (ancho - titulo.width()) % 2 != 0 {
        ancho += 1;
    }

    let mut lineas = vec![
        Line::default(),
        Line::default(),
        Line::default(),
        titulo,
        Line::default(),
        nombre,
        Line::default(),
    ];

    lineas.extend(recuentos.into_iter().map(|linea| Line::from(linea).centered()));

    lineas.push(Line::default());

    lineas.extend(explicacion.iter().map(|linea| Line::from(*linea).centered()));

    lineas.extend([
        Line::default(),
        Line::default(),
        Line::default(),
        boton,
        Line::default(),
    ]);

    let margen = AYUDA_MARGEN_HORIZONTAL + ELIMINAR_RAMA_MARGEN_EXTRA;

    let caja = centrar(
        frame.area(),
        ancho as u16 + 2 * margen + 2,
        lineas.len() as u16 + 2,
    );

    let bloque = Block::default()
        .title(" Aviso ")
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .padding(Padding::horizontal(margen));

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );
}

// ======================================================
// Si `texto` no cabe en `ancho` columnas, se quita por el
// principio y empieza por "…" (se ve el final).
// ======================================================

fn recortar_por_delante(texto: &str, ancho: usize) -> String {
    if texto.width() <= ancho {
        return texto.to_string();
    }

    let limite = ancho.saturating_sub(1);
    let mut final_texto: Vec<char> = Vec::new();
    let mut usado = 0;

    for c in texto.chars().rev() {
        let ancho_c = c.width().unwrap_or(0);

        if usado + ancho_c > limite {
            break;
        }

        usado += ancho_c;
        final_texto.push(c);
    }

    final_texto.reverse();

    format!("…{}", final_texto.into_iter().collect::<String>())
}

// ======================================================
// Antes de dibujar una lista: si caben todas sus líneas
// se empieza por la primera y, si no, sin dejar hueco al
// final. Así, tras cambiar el tamaño de la pantalla o
// saltar a otra rama (ir a un resultado de la búsqueda),
// no se queda oculta la primera línea ('root') con sitio
// de sobra. ratatui ya se encarga de que se vea la
// seleccionada.
// ======================================================

fn ajustar_desplazamiento_lista(estado: &mut ratatui::widgets::ListState, total: usize, filas: usize) {
    let maximo = total.saturating_sub(filas);

    if estado.offset() > maximo {
        *estado.offset_mut() = maximo;
    }
}

// ======================================================
// Ventana "Buscar" (F8): como "Editar título", con borde
// doble y el ancho de "Nueva / Editar nota"
// (ANCHO_EDICION_NOTAS, o la pantalla si es menor). Enter busca y Esc cancela (en la línea
// inferior).
//
//   ╔ Buscar ══════════════════════════════════════╗
//   ║                                              ║
//   ║ [texto a buscar                            ] ║
//   ║                                              ║
//   ╚══════════════════════════════════════════════╝
// ======================================================

fn draw_buscar(
    frame: &mut Frame,
    estilo: Style,
    ancho: u16,
    buscar: &Buscar,
) {
    let caja = centrar(frame.area(), ancho, EDITAR_TITULO_ALTO);

    let bloque = Block::default()
        .title(" Buscar ")
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .padding(Padding::horizontal(1))
        .style(estilo);

    let interior = bloque.inner(caja);

    let ancho_campo = (interior.width as usize).saturating_sub(2);

    let (spans, cursor) = campo_spans(&buscar.texto, ancho_campo, true);

    let lineas = vec![
        Line::default(),
        linea_campo("[".to_string(), spans, "]".to_string()),
        Line::default(),
    ];

    limpiar_hueco(frame, caja, estilo);

    frame.render_widget(
        Paragraph::new(lineas).block(bloque),
        caja,
    );

    frame.set_cursor_position(Position::new(
        interior.x + 1 + cursor as u16,
        interior.y + EDITAR_TITULO_FILA_CAMPO,
    ));
}

// ======================================================
// Pantalla de resultados de la búsqueda (F8):
//
//   rama completa, con iconos (🌳 root / 📂 Proyectos)
//   "título completo de la nota"
//   Creada el ... - Modificada el ...
//   ┌ Resultados (n) ┐┌ Vista de la Nota ──────────┐
//   │▶ nota 1        ││ texto de la nota           │
//   │  nota 2        ││                            │
//   └────────────────┘└────────────────────────────┘
//   línea inferior con sus teclas
//
// Las tres filas de arriba van centradas, con los colores
// de las líneas superior e inferior, y son de la nota
// seleccionada. Los paneles usan los anchos de
// Estructura y de Notas / Vista de la Nota; el que tiene
// el foco (Tab) va con borde doble.
// ======================================================

fn draw_resultados(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
) {
    let colores = app.colores;
    let proporciones = app.proporciones;
    let estilo_lineas = colores.lineas_sup_inf.estilo();

    let filas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(LINEA_INFERIOR_ALTO),
        ])
        .split(area);

    for fila in [filas[0], filas[1], filas[2], filas[4]] {
        frame.render_widget(Block::new().style(estilo_lineas), fila);
    }

    //
    // Rama, título y fechas de la nota seleccionada.
    //
    let (ruta, titulo, fechas) = match app.resultados.as_ref().and_then(Resultados::seleccionada) {
        Some(encontrada) => {
            let fecha = |valor: &str| {
                if valor.is_empty() { SIN_FECHA.to_string() } else { valor.to_string() }
            };

            (
                app.ruta_rama(encontrada.id_arbol),
                format!("\"{}\"", encontrada.nota.titulo),
                vec![
                    Span::styled("Creada el", Style::new().bold()),
                    Span::raw(format!(" {} - ", fecha(&encontrada.nota.creada))),
                    Span::styled("Modificada el", Style::new().bold()),
                    Span::raw(format!(" {}", fecha(&encontrada.nota.modificada))),
                ],
            )
        }

        None => (String::new(), String::new(), Vec::new()),
    };

    let centrada = |spans: Vec<Span<'static>>, zona: Rect, frame: &mut Frame| {
        frame.render_widget(
            Paragraph::new(recortar_spans(spans, zona.width as usize))
                .alignment(Alignment::Center),
            zona,
        );
    };

    //
    // Si la rama no cabe, se recorta por el principio
    // (desde 'root'), que es lo menos útil.
    //
    let ruta = recortar_por_delante(&ruta, filas[0].width as usize);

    centrada(vec![Span::raw(ruta)], filas[0], frame);
    centrada(vec![Span::styled(titulo, Style::new().bold())], filas[1], frame);
    centrada(fechas, filas[2], frame);

    let columnas = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(proporciones.estructura_ancho),
            Constraint::Percentage(proporciones.notas_vista_nota_ancho),
        ])
        .split(filas[3]);

    app.zonas.resultados_lista = columnas[0];
    app.zonas.resultados_nota = columnas[1];

    let Some(resultados) = app.resultados.as_mut() else {
        return;
    };

    //
    // Lista de notas encontradas, con la barra de scroll a
    // la izquierda (como en Estructura) si no caben.
    //
    let bloque_lista = crear_bloque(
        &format!("Resultados ({})", resultados.notas.len()),
        !resultados.en_nota,
        colores.estructura.estilo(),
    );

    let interior_lista = bloque_lista.inner(columnas[0]);

    let zona_lista = Rect {
        x: interior_lista.x + 2,
        width: interior_lista.width.saturating_sub(2),
        ..interior_lista
    };

    resultados.filas = zona_lista.height as usize;

    let ancho_lista = zona_lista.width as usize;

    let items: Vec<ListItem> = resultados
        .notas
        .iter()
        .map(|encontrada| ListItem::new(recortar(&encontrada.nota.titulo, ancho_lista)))
        .collect();

    let total = items.len();

    let estilo_seleccion = if resultados.en_nota {
        Style::new().bold()
    } else {
        Style::new().reversed()
    };

    frame.render_widget(bloque_lista, columnas[0]);

    ajustar_desplazamiento_lista(&mut resultados.estado, total, resultados.filas);

    frame.render_stateful_widget(
        List::new(items).highlight_style(estilo_seleccion),
        zona_lista,
        &mut resultados.estado,
    );

    if total > resultados.filas {
        let mut estado_barra = ScrollbarState::new(total)
            .viewport_content_length(resultados.filas)
            .position(resultados.estado.selected().unwrap_or(0));

        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalLeft)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("█")
                .track_style(Style::new().dark_gray())
                .thumb_style(Style::new().dark_gray()),
            interior_lista,
            &mut estado_barra,
        );
    }

    //
    // La nota seleccionada, solo lectura.
    //
    let bloque_vista = crear_bloque(
        "Vista de la Nota",
        resultados.en_nota,
        colores.vista_nota.estilo(),
    );

    let interior_vista = bloque_vista.inner(columnas[1]);

    frame.render_widget(bloque_vista, columnas[1]);

    if let Some(vista) = resultados.vista.as_mut() {
        draw_texto_vista(frame, vista, interior_vista);
    }

    draw_linea_inferior(frame, app, filas[4]);
}

// ======================================================
// Parte visible de un campo de `ancho` columnas y
// columna del cursor dentro de ella. Si el texto no cabe
// se desplaza para que el cursor siempre se vea; se deja
// una columna libre para el cursor al final del texto.
// ======================================================

fn ventana_campo(
    campo: &CampoTexto,
    ancho: usize,
) -> (String, usize, usize) {

    let caracteres: Vec<char> = campo.texto.chars().collect();
    let limite = ancho.saturating_sub(1);

    //
    // Primer carácter visible: se retrocede desde el
    // cursor mientras quepa.
    //
    let mut inicio = campo.cursor;
    let mut usado = 0;

    while inicio > 0 {
        let ancho_c = caracteres[inicio - 1].width().unwrap_or(0);

        if usado + ancho_c > limite {
            break;
        }

        usado += ancho_c;
        inicio -= 1;
    }

    //
    // Si cabe desde el principio, se muestra desde ahí.
    //
    let ancho_hasta_cursor: usize = caracteres[..campo.cursor]
        .iter()
        .map(|c| c.width().unwrap_or(0))
        .sum();

    if ancho_hasta_cursor <= limite {
        inicio = 0;
    }

    let mut visible = String::new();
    let mut columna_cursor = 0;
    let mut usado = 0;

    for (i, c) in caracteres.iter().enumerate().skip(inicio) {

        if i == campo.cursor {
            columna_cursor = usado;
        }

        let ancho_c = c.width().unwrap_or(0);

        if usado + ancho_c > ancho {
            break;
        }

        usado += ancho_c;
        visible.push(*c);
    }

    if campo.cursor >= caracteres.len() {
        columna_cursor = usado;
    }

    (visible, columna_cursor, inicio)
}

// ======================================================
// Contenido de un campo (lo que va entre "[" y "]"):
// la parte visible rellena con espacios hasta `ancho`,
// con la selección en vídeo inverso si el campo tiene el
// foco (`activo`), y la columna del cursor.
// ======================================================

fn campo_spans(
    campo: &CampoTexto,
    ancho: usize,
    activo: bool,
) -> (Vec<Span<'static>>, usize) {

    let (visible, cursor, inicio) = ventana_campo(campo, ancho);
    let relleno = rellenar(&visible, ancho);

    let Some((desde, hasta)) = campo.seleccion().filter(|_| activo) else {
        return (vec![Span::raw(relleno)], cursor);
    };

    //
    // Posiciones de la selección dentro de lo visible.
    //
    let total = visible.chars().count();
    let desde = desde.saturating_sub(inicio).min(total);
    let hasta = hasta.saturating_sub(inicio).min(total);

    let trozo = |a: usize, b: usize| -> String {
        relleno.chars().skip(a).take(b - a).collect()
    };

    let resto: String = relleno.chars().skip(hasta).collect();

    (
        vec![
            Span::raw(trozo(0, desde)),
            Span::styled(trozo(desde, hasta), Style::new().reversed()),
            Span::raw(resto),
        ],
        cursor,
    )
}

// Línea de un campo: `antes` (etiqueta y "["), el
// contenido (campo_spans) y `despues` ("]" y lo que siga).
fn linea_campo(
    antes: String,
    contenido: Vec<Span<'static>>,
    despues: String,
) -> Line<'static> {
    let mut spans = vec![Span::raw(antes)];
    spans.extend(contenido);
    spans.push(Span::raw(despues));
    Line::from(spans)
}

// Carácter del icono, o "?" si el código no es válido.
fn vista_previa_icono(
    codigo: &str,
) -> String {
    match normalizar_icono(codigo) {
        Some(codigo) => unicode_a_caracter(&codigo),
        None => "?".to_string(),
    }
}

// Rellena con espacios hasta `ancho` columnas.
fn rellenar(
    texto: &str,
    ancho: usize,
) -> String {

    let usado = Line::from(texto).width();

    format!(
        "{}{}",
        texto,
        " ".repeat(ancho.saturating_sub(usado))
    )
}

// ======================================================
// Borra el hueco de una ventana que se dibuja encima de
// los paneles. Además del propio hueco, se borra cada
// carácter ancho (emoji de 2 columnas) que empieza justo
// a la izquierda y se mete en la primera columna: si no,
// al pasar el buffer al terminal se salta esa columna
// (la da por ocupada por el emoji) y el borde izquierdo
// no se dibuja o se ve el icono de debajo.
// ======================================================

fn limpiar_hueco(
    frame: &mut Frame,
    caja: Rect,
    estilo: Style,
) {
    if caja.x > 0 {

        let buffer = frame.buffer_mut();

        for y in caja.top()..caja.bottom() {

            if let Some(celda) = buffer.cell_mut((caja.x - 1, y)) {

                if celda.symbol().width() > 1 {
                    celda.reset();
                }
            }
        }
    }

    frame.render_widget(Clear, caja);

    //
    // Colores del "resto de paneles" en todo el hueco.
    //
    frame.render_widget(Block::new().style(estilo), caja);
}

fn centrar(
    area: Rect,
    ancho: u16,
    alto: u16,
) -> Rect {

    let ancho = ancho.min(area.width);
    let alto = alto.min(area.height);

    Rect {
        x: area.x + (area.width - ancho) / 2,
        y: area.y + (area.height - alto) / 2,
        width: ancho,
        height: alto,
    }
}
