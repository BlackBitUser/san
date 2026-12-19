use std::collections::{
    HashMap,
    HashSet,
};

use rusqlite::{
    Connection,
    OptionalExtension,
};

use unicode_width::{
    UnicodeWidthChar,
    UnicodeWidthStr,
};

use crate::config;
use crate::database;

// ======================================================
// Ramas protegidas, reconocidas por su ID. No se pueden
// eliminar ni renombrar: conservan siempre su nombre
// original. El resto de nombres pueden repetirse.
//   - 'root'        ID 0, raíz del árbol (ID_PADRE NULL).
//   - 'Eliminadas'  ID -1, la papelera. Cuelga siempre
//                   de 'root' y se crea en cada carga si
//                   no existe. SQLite nunca asigna IDs
//                   negativos a las ramas nuevas.
//
// Que una rama o una nota esté eliminada lo indica solo
// su ubicación: estar dentro de 'Eliminadas'.
//
// Al cargar el árbol pasan a 'Eliminadas':
//   - las notas huérfanas (ID_ARBOL apunta a una rama
//     inexistente);
//   - las ramas huérfanas (ID_PADRE apunta a una rama
//     inexistente, o es NULL sin ser 'root'), con todo
//     su contenido.
// ======================================================

pub const ID_ARBOL_ROOT: i64 = 0;
pub const ID_ARBOL_ELIMINADAS: i64 = -1;

// Nombres fijos de las ramas protegidas (no se pueden
// renombrar; si en la BBDD no coinciden, se corrigen al
// cargar el árbol) e icono con el que se crea
// 'Eliminadas'.
pub const TEXTO_RAMA_ROOT: &str = "root";
pub const TEXTO_RAMA_ELIMINADAS: &str = "Eliminadas";
const ICONO_RAMA_ELIMINADAS: &str = "U+1F5D1";

// Valores de TB_ARBOL.ESTADO_RAMA.
const ESTADO_RAMA_EXPANDIDA: i64 = 0;
const ESTADO_RAMA_CONTRAIDA: i64 = 1;

const ELIPSIS: &str = "…";

pub struct NotasReasignadas {
    pub notas_a_eliminadas: usize,
    pub ramas_a_eliminadas: usize,
}

#[derive(Clone)]
pub struct Rama {
    pub id_arbol: i64,
    pub id_padre: Option<i64>,
    pub icono: String,
    pub texto: String,
    pub total_notas: i64,
}

// ======================================================
// Nodo ya posicionado en el árbol, listo para dibujar.
// `prefijo` incluye las líneas (│, ├─, └─); está
// vacío en los nodos de primer nivel.
// ======================================================

#[derive(Clone)]
pub struct NodoArbol {
    pub id_arbol: i64,
    pub nivel: usize,
    pub tiene_hijos: bool,
    pub es_eliminadas: bool,
    //
    // Rama que cuelga (directa o indirectamente) de
    // 'Eliminadas': ya está en la papelera.
    //
    pub en_eliminadas: bool,
    pub prefijo: String,
    pub icono: String,
    pub texto: String,
    pub total_notas: i64,
}

impl NodoArbol {

    //
    // Si la línea no cabe en `ancho` columnas se recorta
    // el texto de la rama con "…"; el contador de notas
    // se mantiene siempre visible.
    //
    // Una rama contraída con ramas por debajo muestra
    // ICONO_RAMA_CONTRAIDA delante del icono, en lugar
    // del espacio que lo separa de las líneas.
    //
    // La rama cuyas notas se ven en el panel Notas
    // (`con_notas`) lleva ICONO_RAMA_NOTAS en la última
    // columna, junto al borde derecho; el resto de la
    // línea se recorta para dejarle sitio y un espacio
    // delante.
    //
    pub fn linea(&self, ancho: usize, contraida: bool, con_notas: bool) -> String {

        if con_notas {
            let marca = config::ICONO_RAMA_NOTAS;
            let resto = ancho.saturating_sub(marca.width() + 1);
            let linea = self.linea(resto, contraida, false);
            let hueco = ancho.saturating_sub(linea.width() + marca.width());

            return format!("{}{}{}", linea, " ".repeat(hueco), marca);
        }

        let icono =
            unicode_a_caracter(
                &self.icono
            );

        let marca =
            if contraida && self.tiene_hijos {
                config::ICONO_RAMA_CONTRAIDA
            } else if self.prefijo.is_empty() {
                ""
            } else {
                " "
            };

        let inicio =
            format!(
                "{}{}{} ",
                self.prefijo,
                marca,
                icono
            );

        let contador =
            format!(" ({})", self.total_notas);

        let disponible = ancho.saturating_sub(
            inicio.width() + contador.width()
        );

        format!(
            "{}{}{}",
            inicio,
            recortar(&self.texto, disponible),
            contador
        )
    }
}

// ======================================================
// Devuelve los nodos del árbol y las notas huérfanas que
// se han reasignado durante la carga.
// ======================================================

// ======================================================
// Nota de una rama, lista para el panel Notas.
// ======================================================

pub struct Nota {
    pub id_nota: i64,
    pub titulo: String,
    //
    // Fechas de creación y de última modificación, tal
    // como están (sin espacios ni saltos sobrantes); la de
    // modificación puede estar vacía.
    //
    pub creada: String,
    pub modificada: String,
}

impl Nota {

    //
    // En `ancho` columnas: la primera para la marca (▶ si
    // es la nota que se ve en "Vista de la Nota"; si no,
    // un espacio), un espacio de separación y el título,
    // recortado con "…" si no cabe ("▶ Compras").
    //
    pub fn linea(&self, ancho: usize, en_vista: bool) -> String {

        let marca = if en_vista {
            config::ICONO_NOTA_VISTA
        } else {
            " "
        };

        let titulo = recortar(&self.titulo, ancho.saturating_sub(2));

        format!("{} {}", marca, titulo)
    }

    //
    // Línea de la nota al marcar varias notas: dos
    // columnas para la marca (✅ si está marcada; si no,
    // espacios), un espacio de separación y el título.
    //
    pub fn linea_marcar(&self, ancho: usize, marcada: bool) -> String {

        let marca = if marcada {
            config::ICONO_NOTA_MARCADA
        } else {
            "  "
        };

        let titulo = recortar(&self.titulo, ancho.saturating_sub(3));

        format!("{} {}", marca, titulo)
    }
}

// ======================================================
// Notas de la rama `id_arbol`, en orden alfabético del
// título (sin distinguir mayúsculas).
// ======================================================

pub fn cargar_notas(
    id_arbol: i64,
) -> Result<Vec<Nota>, Box<dyn std::error::Error>> {

    let conn = database::abrir_conexion()?;

    let mut stmt = conn.prepare(
        "
        SELECT
            ID_NOTA,
            TITULO_NOTA,
            FECHA_CREADA_NOTA,
            FECHA_MODIFICADA_NOTA
        FROM TB_NOTAS
        WHERE ID_ARBOL = ?1
        ORDER BY TITULO_NOTA COLLATE NOCASE, ID_NOTA
        ",
    )?;

    let notas = stmt
        .query_map([id_arbol], |row| {

            let creada: String = row.get(2)?;
            let modificada: Option<String> = row.get(3)?;

            let creada = creada.trim().to_string();
            let modificada = modificada.unwrap_or_default().trim().to_string();

            let titulo: String = row.get(1)?;

            Ok(Nota {
                id_nota: row.get(0)?,
                titulo: titulo.trim().to_string(),
                creada,
                modificada,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(notas)
}

// ======================================================
// Texto de la nota `id_nota` (vacío si no tiene).
// ======================================================

pub fn cargar_texto_nota(
    id_nota: i64,
) -> Result<String, Box<dyn std::error::Error>> {

    let conn = database::abrir_conexion()?;

    let texto: Option<String> = conn.query_row(
        "SELECT TEXTO_NOTA FROM TB_NOTAS WHERE ID_NOTA = ?1",
        [id_nota],
        |row| row.get(0),
    )?;

    Ok(texto.unwrap_or_default())
}

pub fn cargar_arbol() -> Result<(Vec<NodoArbol>, NotasReasignadas), Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let huerfanas = reasignar_notas_huerfanas(&mut conn)?;

    let mut stmt = conn.prepare(
        "
        SELECT
            A.ID_ARBOL,
            A.ID_PADRE,
            A.ICONO_RAMA,
            A.TEXTO_RAMA,

            (
                SELECT COUNT(*)
                FROM TB_NOTAS N
                WHERE N.ID_ARBOL = A.ID_ARBOL
            ) AS TOTAL_NOTAS

        FROM TB_ARBOL A
        "
    )?;

    let ramas_iter = stmt.query_map(
        [],
        |row| {
        Ok(
            Rama {
                id_arbol: row.get(0)?,
                id_padre: row.get(1)?,
                icono: row.get(2)?,
                texto: row.get(3)?,
                total_notas: row.get(4)?,
            }
        )
    })?;

    let mut ramas = Vec::new();

    for rama in ramas_iter {
        ramas.push(rama?);
    }

    let mut nodos = Vec::new();
    let mut visitados = HashSet::new();

    construir(
        &agrupar_hijos(ramas),
        None,
        String::new(),
        true,
        0,
        false,
        &mut visitados,
        &mut nodos,
    );

    Ok((nodos, huerfanas))
}

// ======================================================
// Agrupa las ramas por su padre, cada grupo en el orden
// en que se dibuja el árbol.
// ======================================================

fn agrupar_hijos(
    ramas: Vec<Rama>,
) -> HashMap<Option<i64>, Vec<Rama>> {

    let mut hijos: HashMap<Option<i64>, Vec<Rama>> =
        HashMap::new();

    for rama in ramas {

        hijos
            .entry(rama.id_padre)
            .or_default()
            .push(rama);
    }

    for lista in hijos.values_mut() {

        //
        // Orden alfabético, salvo 'Eliminadas', que va
        // siempre al final.
        //
        lista.sort_by(|a, b| {

            es_eliminadas(a)
                .cmp(&es_eliminadas(b))
                .then_with(|| {
                    a.texto
                        .to_lowercase()
                        .cmp(
                            &b.texto.to_lowercase()
                        )
                })
        });
    }

    hijos
}

// ======================================================
// Líneas del árbol del fichero `ruta`, con todas las
// ramas expandidas, para "san --arboldb". El fichero se
// abre solo para lectura: no se toca nada (tampoco se
// reasignan las huérfanas, que no se ven porque no
// cuelgan de 'root').
// ======================================================

pub fn lineas_arbol(
    ruta: &std::path::Path,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {

    let conn = Connection::open_with_flags(
        ruta,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;

    let mut stmt = conn.prepare(
        "
        SELECT
            A.ID_ARBOL,
            A.ID_PADRE,
            A.ICONO_RAMA,
            A.TEXTO_RAMA,

            (
                SELECT COUNT(*)
                FROM TB_NOTAS N
                WHERE N.ID_ARBOL = A.ID_ARBOL
            ) AS TOTAL_NOTAS

        FROM TB_ARBOL A
        "
    )?;

    let ramas = stmt
        .query_map([], |row| {
            Ok(
                Rama {
                    id_arbol: row.get(0)?,
                    id_padre: row.get(1)?,
                    icono: row.get(2)?,
                    texto: row.get(3)?,
                    total_notas: row.get(4)?,
                }
            )
        })?
        .collect::<Result<Vec<Rama>, _>>()?;

    let mut nodos = Vec::new();
    let mut visitados = HashSet::new();

    construir(
        &agrupar_hijos(ramas),
        None,
        String::new(),
        true,
        0,
        false,
        &mut visitados,
        &mut nodos,
    );

    //
    // Sin límite de ancho: la línea sale entera, como en
    // el panel Estructura pero sin recortar.
    //
    Ok(
        nodos
            .iter()
            .map(|nodo| nodo.linea(usize::MAX, false, false))
            .collect()
    )
}

fn es_eliminadas(
    rama: &Rama,
) -> bool {

    rama.id_arbol == ID_ARBOL_ELIMINADAS
}

fn reasignar_notas_huerfanas(
    conn: &mut Connection,
) -> Result<NotasReasignadas, Box<dyn std::error::Error>> {

    let tx = conn.transaction()?;

    //
    // Las notas huérfanas se identifican ANTES de crear
    // 'Eliminadas', para contarlas bien aunque alguna
    // apunte al ID de la papelera cuando aún no existe.
    //
    let notas_huerfanas: Vec<i64> = {

        let mut stmt = tx.prepare(
            "
            SELECT ID_NOTA
            FROM TB_NOTAS
            WHERE ID_ARBOL NOT IN (
                SELECT ID_ARBOL
                FROM TB_ARBOL
            )
            "
        )?;

        stmt.query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };

    //
    // Igual con las ramas huérfanas.
    //
    let ramas_huerfanas: Vec<i64> = {

        let mut stmt = tx.prepare(
            "
            SELECT ID_ARBOL
            FROM TB_ARBOL
            WHERE ID_ARBOL NOT IN (?1, ?2)
              AND (
                    ID_PADRE IS NULL
                    OR ID_PADRE NOT IN (
                        SELECT ID_ARBOL
                        FROM TB_ARBOL
                    )
                  )
            "
        )?;

        //
        // 'root' y 'Eliminadas' nunca son huérfanas: el
        // padre de 'Eliminadas' lo corrige
        // obtener_o_crear_eliminadas.
        //
        stmt.query_map((ID_ARBOL_ROOT, ID_ARBOL_ELIMINADAS), |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };

    //
    // 'root' conserva siempre su nombre original.
    //
    tx.execute(
        "
        UPDATE TB_ARBOL
        SET TEXTO_RAMA = ?2
        WHERE ID_ARBOL = ?1
          AND TEXTO_RAMA IS NOT ?2
        ",
        (ID_ARBOL_ROOT, TEXTO_RAMA_ROOT),
    )?;

    //
    // 'Eliminadas' debe existir siempre, haya o no algo
    // que mover.
    //
    let id_eliminadas =
        obtener_o_crear_eliminadas(&tx)?;

    {
        let mut stmt = tx.prepare(
            "
            UPDATE TB_NOTAS
            SET ID_ARBOL = ?1
            WHERE ID_NOTA = ?2
            "
        )?;

        for id_nota in &notas_huerfanas {
            stmt.execute((id_eliminadas, id_nota))?;
        }
    }

    for id_arbol in &ramas_huerfanas {
        mover_a_eliminadas(&tx, id_eliminadas, *id_arbol)?;
    }

    //
    // Mover a 'Eliminadas' cuenta como cambio.
    //
    if !notas_huerfanas.is_empty() || !ramas_huerfanas.is_empty() {
        database::marcar_actualizacion(&tx)?;
    }

    tx.commit()?;

    Ok(NotasReasignadas {
        notas_a_eliminadas: notas_huerfanas.len(),
        ramas_a_eliminadas: ramas_huerfanas.len(),
    })
}

pub fn obtener_o_crear_eliminadas(
    conn: &Connection,
) -> Result<i64, Box<dyn std::error::Error>> {

    let existe: Option<i64> = conn
        .query_row(
            "
            SELECT ID_ARBOL
            FROM TB_ARBOL
            WHERE ID_ARBOL = ?1
            ",
            [ID_ARBOL_ELIMINADAS],
            |row| row.get(0),
        )
        .optional()?;

    if existe.is_some() {

        //
        // Debe colgar siempre de 'root' y llamarse
        // 'Eliminadas'.
        //
        conn.execute(
            "
            UPDATE TB_ARBOL
            SET ID_PADRE = ?2,
                TEXTO_RAMA = ?3
            WHERE ID_ARBOL = ?1
              AND (
                    ID_PADRE IS NOT ?2
                    OR TEXTO_RAMA IS NOT ?3
                  )
            ",
            (ID_ARBOL_ELIMINADAS, ID_ARBOL_ROOT, TEXTO_RAMA_ELIMINADAS),
        )?;

        return Ok(ID_ARBOL_ELIMINADAS);
    }

    conn.execute(
        "
        INSERT INTO TB_ARBOL
        (
            ID_ARBOL,
            ID_PADRE,
            ICONO_RAMA,
            TEXTO_RAMA
        )
        VALUES
        (
            ?1,
            ?2,
            ?3,
            ?4
        )
        ",
        (
            ID_ARBOL_ELIMINADAS,
            ID_ARBOL_ROOT,
            ICONO_RAMA_ELIMINADAS,
            TEXTO_RAMA_ELIMINADAS,
        ),
    )?;

    Ok(ID_ARBOL_ELIMINADAS)
}

// ======================================================
// Inserta una rama nueva colgando de `id_padre` y
// devuelve su ID_ARBOL. Los nombres pueden repetirse.
// ======================================================

pub fn insertar_rama(
    id_padre: i64,
    icono: &str,
    texto: &str,
) -> Result<i64, Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    tx.execute(
        "
        INSERT INTO TB_ARBOL
        (
            ID_PADRE,
            ICONO_RAMA,
            TEXTO_RAMA
        )
        VALUES
        (
            ?1,
            ?2,
            ?3
        )
        ",
        (id_padre, icono, texto),
    )?;

    let id_arbol = tx.last_insert_rowid();

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(id_arbol)
}

// ======================================================
// Cambia el icono y el texto de la rama `id_arbol`.
// ======================================================

pub fn modificar_rama(
    id_arbol: i64,
    icono: &str,
    texto: &str,
) -> Result<(), Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    tx.execute(
        "
        UPDATE TB_ARBOL
        SET ICONO_RAMA = ?2,
            TEXTO_RAMA = ?3
        WHERE ID_ARBOL = ?1
        ",
        (id_arbol, icono, texto),
    )?;

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

// ======================================================
// Elimina la rama `id_arbol`: la mueve, con todas sus
// ramas y notas, a 'Eliminadas' (la papelera). Las notas
// no se tocan; siguen en sus ramas.
// ======================================================

pub fn eliminar_rama(
    id_arbol: i64,
) -> Result<(), Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let id_eliminadas = obtener_o_crear_eliminadas(&tx)?;

    mover_a_eliminadas(&tx, id_eliminadas, id_arbol)?;

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

// ======================================================
// Borra de forma permanente la rama `id_arbol` con todas
// sus ramas por debajo y todas sus notas. Se usa para
// vaciar ramas de la papelera. Todo en una única
// transacción. 'root' y 'Eliminadas' nunca se borran.
// ======================================================

pub fn borrar_rama_permanente(
    id_arbol: i64,
) -> Result<(), Box<dyn std::error::Error>> {

    if id_arbol == ID_ARBOL_ROOT || id_arbol == ID_ARBOL_ELIMINADAS {
        return Err("las ramas 'root' y 'Eliminadas' no se pueden borrar".into());
    }

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    //
    // La rama y todas sus descendientes.
    //
    let ramas = "
        WITH RECURSIVE RAMAS(ID) AS (
            SELECT ?1
            UNION
            SELECT A.ID_ARBOL
            FROM TB_ARBOL A
            JOIN RAMAS R ON A.ID_PADRE = R.ID
        )
    ";

    tx.execute(
        &format!(
            "{} DELETE FROM TB_NOTAS WHERE ID_ARBOL IN (SELECT ID FROM RAMAS)",
            ramas
        ),
        [id_arbol],
    )?;

    //
    // Un único DELETE para todas las ramas: las FOREIGN
    // KEY se comprueban al final de la sentencia, cuando
    // ya no queda ninguna hija apuntando a su padre.
    //
    tx.execute(
        &format!(
            "{} DELETE FROM TB_ARBOL WHERE ID_ARBOL IN (SELECT ID FROM RAMAS)",
            ramas
        ),
        [id_arbol],
    )?;

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

// ======================================================
// Cuelga la rama `id_arbol` (con todo su contenido) de
// 'Eliminadas'. Conserva su nombre aunque allí ya haya
// otra rama que se llame igual.
// ======================================================

fn mover_a_eliminadas(
    conn: &Connection,
    id_eliminadas: i64,
    id_arbol: i64,
) -> Result<(), Box<dyn std::error::Error>> {

    conn.execute(
        "
        UPDATE TB_ARBOL
        SET ID_PADRE = ?1
        WHERE ID_ARBOL = ?2
        ",
        (id_eliminadas, id_arbol),
    )?;

    Ok(())
}

// ======================================================
// Traslada la rama `id_arbol` (con todo lo que tiene por
// debajo: ramas y notas) para que cuelgue de `id_destino`.
// Basta con cambiar su ID_PADRE. Se rechaza si el destino
// es la propia rama o uno de sus descendientes, o si está
// en la papelera; 'root' y 'Eliminadas' no se trasladan.
// ======================================================

pub fn trasladar_rama(
    id_arbol: i64,
    id_destino: i64,
) -> Result<(), Box<dyn std::error::Error>> {

    if id_arbol == ID_ARBOL_ROOT || id_arbol == ID_ARBOL_ELIMINADAS {
        return Err("las ramas 'root' y 'Eliminadas' no se trasladan".into());
    }

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    //
    // Antecesores del destino (incluido él mismo): no
    // pueden contener la rama trasladada ni 'Eliminadas'.
    //
    let prohibido: bool = tx.query_row(
        "
        WITH RECURSIVE ANTECESORES(ID) AS (
            SELECT ?1
            UNION
            SELECT A.ID_PADRE
            FROM TB_ARBOL A
            JOIN ANTECESORES X ON A.ID_ARBOL = X.ID
            WHERE A.ID_PADRE IS NOT NULL
        )
        SELECT COUNT(*) > 0
        FROM ANTECESORES
        WHERE ID IN (?2, ?3)
        ",
        (id_destino, id_arbol, ID_ARBOL_ELIMINADAS),
        |row| row.get(0),
    )?;

    if prohibido {
        return Err("destino no válido".into());
    }

    let cambiadas = tx.execute(
        "
        UPDATE TB_ARBOL
        SET ID_PADRE = ?1
        WHERE ID_ARBOL = ?2
        ",
        (id_destino, id_arbol),
    )?;

    if cambiadas != 1 {
        return Err("la rama ya no existe".into());
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

// ======================================================
// Duplica la rama `id_arbol` con todo lo que cuelga de
// ella (ramas y notas) dentro de `id_destino` y devuelve
// el ID_ARBOL de la copia. La copia de la rama principal
// se llama "(Copia) X" (PREFIJO_COPIA); las demás
// conservan su nombre.
// Se conservan iconos, ESTADO_RAMA y las fechas de las
// notas. Mismas restricciones que al trasladar: el
// destino no puede ser la propia rama ni uno de sus
// descendientes, ni estar en la papelera; 'root',
// 'Eliminadas' y su contenido no se duplican. Todo en
// una única transacción.
// ======================================================

pub fn duplicar_rama(
    id_arbol: i64,
    id_destino: i64,
) -> Result<i64, Box<dyn std::error::Error>> {

    if id_arbol == ID_ARBOL_ROOT || id_arbol == ID_ARBOL_ELIMINADAS {
        return Err("las ramas 'root' y 'Eliminadas' no se duplican".into());
    }

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let antecesores = "
        WITH RECURSIVE ANTECESORES(ID) AS (
            SELECT ?1
            UNION
            SELECT A.ID_PADRE
            FROM TB_ARBOL A
            JOIN ANTECESORES X ON A.ID_ARBOL = X.ID
            WHERE A.ID_PADRE IS NOT NULL
        )
    ";

    //
    // La rama duplicada no puede estar en la papelera.
    //
    let origen_eliminado: bool = tx.query_row(
        &format!(
            "{} SELECT COUNT(*) > 0 FROM ANTECESORES WHERE ID = ?2",
            antecesores
        ),
        (id_arbol, ID_ARBOL_ELIMINADAS),
        |row| row.get(0),
    )?;

    if origen_eliminado {
        return Err("las ramas de 'Eliminadas' no se duplican".into());
    }

    let existe: bool = tx.query_row(
        "SELECT COUNT(*) > 0 FROM TB_ARBOL WHERE ID_ARBOL = ?1",
        [id_destino],
        |row| row.get(0),
    )?;

    if !existe {
        return Err("la rama de destino ya no existe".into());
    }

    //
    // Antecesores del destino (incluido él mismo): no
    // pueden contener la rama duplicada ni 'Eliminadas'.
    //
    let prohibido: bool = tx.query_row(
        &format!(
            "{} SELECT COUNT(*) > 0 FROM ANTECESORES WHERE ID IN (?2, ?3)",
            antecesores
        ),
        (id_destino, id_arbol, ID_ARBOL_ELIMINADAS),
        |row| row.get(0),
    )?;

    if prohibido {
        return Err("destino no válido".into());
    }

    //
    // La rama y sus descendientes, cada padre antes que
    // sus hijas (ordenadas por nivel).
    //
    let ramas: Vec<(i64, Option<i64>, String, String, i64)> = {
        let mut stmt = tx.prepare(
            "
            WITH RECURSIVE RAMAS(ID, NIVEL) AS (
                SELECT ?1, 0
                UNION ALL
                SELECT A.ID_ARBOL, R.NIVEL + 1
                FROM TB_ARBOL A
                JOIN RAMAS R ON A.ID_PADRE = R.ID
            )
            SELECT A.ID_ARBOL, A.ID_PADRE, A.ICONO_RAMA,
                   A.TEXTO_RAMA, A.ESTADO_RAMA
            FROM RAMAS R
            JOIN TB_ARBOL A ON A.ID_ARBOL = R.ID
            ORDER BY R.NIVEL, A.ID_ARBOL
            "
        )?;

        let filas = stmt
            .query_map([id_arbol], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })?
            .collect::<Result<_, _>>()?;

        filas
    };

    if ramas.is_empty() {
        return Err("la rama ya no existe".into());
    }

    //
    // ID_ARBOL original -> ID_ARBOL de su copia.
    //
    let mut copias: HashMap<i64, i64> = HashMap::new();

    for (id, id_padre, icono, texto, estado) in &ramas {

        let (padre_copia, texto_copia) = if *id == id_arbol {
            (id_destino, format!("{}{}", crate::config::PREFIJO_COPIA, texto))
        } else {
            let padre = id_padre
                .and_then(|p| copias.get(&p).copied())
                .ok_or("estructura de ramas no válida")?;

            (padre, texto.clone())
        };

        tx.execute(
            "
            INSERT INTO TB_ARBOL
            (
                ID_PADRE,
                ICONO_RAMA,
                TEXTO_RAMA,
                ESTADO_RAMA
            )
            VALUES
            (
                ?1,
                ?2,
                ?3,
                ?4
            )
            ",
            (padre_copia, icono, &texto_copia, estado),
        )?;

        copias.insert(*id, tx.last_insert_rowid());

        tx.execute(
            "
            INSERT INTO TB_NOTAS
            (
                ID_ARBOL,
                TITULO_NOTA,
                TEXTO_NOTA,
                FECHA_CREADA_NOTA,
                FECHA_MODIFICADA_NOTA
            )
            SELECT
                ?1,
                TITULO_NOTA,
                TEXTO_NOTA,
                FECHA_CREADA_NOTA,
                FECHA_MODIFICADA_NOTA
            FROM TB_NOTAS
            WHERE ID_ARBOL = ?2
            ORDER BY ID_NOTA
            ",
            (copias[id], id),
        )?;
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(copias[&id_arbol])
}

// ======================================================
// Exporta la rama `id_arbol` con todo lo que cuelga de
// ella (ramas hijas y notas, de forma recursiva) al
// fichero JSON `ruta` ("nombre.san.json"), creando la
// carpeta si no existe y sobrescribiendo el fichero (el
// aviso lo da quien llama). Devuelve cuántas ramas
// (contando la exportada) y notas se han guardado.
//
//   {
//     "programa": "san",
//     "contenido": "rama",
//     "version": "26.12",
//     "exportada": "18.12.2026 16:30",
//     "rama": {
//       "icono": "📁",
//       "nombre": "Recetas",
//       "contraida": false,
//       "notas": [
//         { "titulo": "...", "texto": "...",
//           "creada": "dd.mm.yyyy hh:mm",
//           "modificada": "dd.mm.yyyy hh:mm" }
//       ],
//       "ramas": [ { ...igual que "rama"... } ]
//     }
//   }
//
// Sin los ID de la base de datos: al importar se crean
// nuevos. 'Eliminadas' y lo que está en ella no se
// exporta; desde 'root' se exporta todo menos la
// papelera, y el fichero lleva además "raiz": true (al
// importarlo no se crea una rama "root": se crea una con
// el nombre del fichero, ver importar_rama).
// ======================================================

pub const EXPORTAR_CONTENIDO_RAMA: &str = "rama";

pub fn exportar_rama(
    id_arbol: i64,
    ruta: &std::path::Path,
) -> Result<(usize, usize), Box<dyn std::error::Error>> {

    if id_arbol == ID_ARBOL_ELIMINADAS {
        return Err("la rama 'Eliminadas' no se exporta".into());
    }

    let conn = database::abrir_conexion()?;

    let en_papelera: bool = conn.query_row(
        "
        WITH RECURSIVE ANTECESORES(ID) AS (
            SELECT ?1
            UNION
            SELECT A.ID_PADRE
            FROM TB_ARBOL A
            JOIN ANTECESORES X ON A.ID_ARBOL = X.ID
            WHERE A.ID_PADRE IS NOT NULL
        )
        SELECT COUNT(*) > 0 FROM ANTECESORES WHERE ID = ?2
        ",
        (id_arbol, ID_ARBOL_ELIMINADAS),
        |row| row.get(0),
    )?;

    if en_papelera {
        return Err("las ramas de 'Eliminadas' no se exportan".into());
    }

    let mut ramas = 0;
    let mut notas = 0;

    let rama = rama_a_json(&conn, id_arbol, &mut ramas, &mut notas)?;

    let mut raiz = serde_json::Map::new();
    raiz.insert("programa".to_string(), config::AJUSTES_PROGRAMA.into());
    raiz.insert("contenido".to_string(), EXPORTAR_CONTENIDO_RAMA.into());
    raiz.insert("version".to_string(), config::VERSION_SAN.into());
    raiz.insert("exportada".to_string(), database::fecha_actual(&conn)?.into());

    if id_arbol == ID_ARBOL_ROOT {
        raiz.insert("raiz".to_string(), true.into());
    }

    raiz.insert("rama".to_string(), rama);

    let texto = serde_json::to_string_pretty(&serde_json::Value::Object(raiz))?;

    if let Some(carpeta) = ruta.parent() {
        std::fs::create_dir_all(carpeta)?;
    }

    std::fs::write(ruta, texto + "\n")?;

    Ok((ramas, notas))
}

//
// Una rama, sus notas y sus ramas hijas (las dos en el
// orden en que se crearon, así al importar se crean en
// el mismo orden), de forma recursiva. 'Eliminadas' se
// salta.
//
fn rama_a_json(
    conn: &Connection,
    id_arbol: i64,
    ramas: &mut usize,
    notas: &mut usize,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {

    let (icono, nombre, estado): (String, String, i64) = conn
        .query_row(
            "SELECT ICONO_RAMA, TEXTO_RAMA, ESTADO_RAMA FROM TB_ARBOL WHERE ID_ARBOL = ?1",
            [id_arbol],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .ok_or("la rama ya no existe")?;

    *ramas += 1;

    let lista_notas: Vec<serde_json::Value> = {
        let mut stmt = conn.prepare(
            "
            SELECT TITULO_NOTA, COALESCE(TEXTO_NOTA, ''),
                   FECHA_CREADA_NOTA, FECHA_MODIFICADA_NOTA
            FROM TB_NOTAS
            WHERE ID_ARBOL = ?1
            ORDER BY ID_NOTA
            ",
        )?;

        let filas = stmt
            .query_map([id_arbol], |row| {
                let mut nota = serde_json::Map::new();
                nota.insert("titulo".to_string(), row.get::<_, String>(0)?.into());
                nota.insert("texto".to_string(), row.get::<_, String>(1)?.into());
                nota.insert("creada".to_string(), row.get::<_, String>(2)?.into());
                nota.insert("modificada".to_string(), row.get::<_, String>(3)?.into());
                Ok(serde_json::Value::Object(nota))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        filas
    };

    *notas += lista_notas.len();

    let hijas: Vec<i64> = {
        let mut stmt = conn.prepare(
            "SELECT ID_ARBOL FROM TB_ARBOL WHERE ID_PADRE = ?1 AND ID_ARBOL <> ?2 ORDER BY ID_ARBOL",
        )?;

        let filas = stmt
            .query_map((id_arbol, ID_ARBOL_ELIMINADAS), |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;

        filas
    };

    let mut lista_ramas = Vec::new();

    for hija in hijas {
        lista_ramas.push(rama_a_json(conn, hija, ramas, notas)?);
    }

    let mut rama = serde_json::Map::new();
    rama.insert("icono".to_string(), icono.into());
    rama.insert("nombre".to_string(), nombre.into());
    rama.insert("contraida".to_string(), (estado != 0).into());
    rama.insert("notas".to_string(), serde_json::Value::Array(lista_notas));
    rama.insert("ramas".to_string(), serde_json::Value::Array(lista_ramas));

    Ok(serde_json::Value::Object(rama))
}

// ======================================================
// Ramas de la base de datos de `conn` que corresponden a
// `buscada` (parámetro --ramaID de la terminal): el
// nombre
// de la rama, con sus padres por delante si se quiere,
// separados por el separador del sistema ("Comandos",
// "Linux/Comandos" o "Linux\Comandos" en Windows). Sin
// distinguir mayúsculas y sin tener en cuenta los puntos
// y espacios del final de cada nombre ("Comandos." vale
// por "Comandos"). La papelera, como si no existiese.
//
// Devuelve, para cada una, su ID_ARBOL y su ruta para
// mostrarla (de la primera rama bajo 'root' hasta ella,
// sin 'root'; la de 'root' es "root").
// ======================================================

//
// Conexión de solo lectura a `ruta` (para --ramaID, que
// solo consulta).
//
pub fn abrir_solo_lectura(
    ruta: &std::path::Path,
) -> Result<Connection, Box<dyn std::error::Error>> {

    Ok(Connection::open_with_flags(
        ruta,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?)
}

pub struct RamaBuscada {
    pub id_arbol: i64,
    pub ruta: String,
}

pub fn buscar_ramas(
    conn: &Connection,
    buscada: &str,
) -> Result<Vec<RamaBuscada>, Box<dyn std::error::Error>> {

    let comparable = |texto: &str| -> String {
        texto
            .trim()
            .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
            .to_lowercase()
    };

    let partes: Vec<String> = buscada
        .split(std::path::MAIN_SEPARATOR)
        .map(comparable)
        .filter(|parte| !parte.is_empty())
        .collect();

    if partes.is_empty() {
        return Ok(Vec::new());
    }

    let ramas = leer_ramas(conn)?;

    let mut encontradas = Vec::new();

    for &id in ramas.keys() {

        let Some(cadena) = cadena_rama(&ramas, id) else {
            continue;
        };

        let coincide = partes.len() <= cadena.len()
            && partes
                .iter()
                .rev()
                .zip(&cadena)
                .all(|(parte, id)| comparable(&ramas[id].1) == *parte);

        if coincide {
            encontradas.push(RamaBuscada { id_arbol: id, ruta: ruta_rama(&ramas, &cadena) });
        }
    }

    encontradas.sort_by(|a, b| a.ruta.to_lowercase().cmp(&b.ruta.to_lowercase()));

    Ok(encontradas)
}

//
// La rama `id_arbol` (parámetro --rama al exportar), con
// su ruta para mostrarla, o None si no existe o está en
// la papelera.
//
pub fn rama_por_id(
    conn: &Connection,
    id_arbol: i64,
) -> Result<Option<RamaBuscada>, Box<dyn std::error::Error>> {

    let ramas = leer_ramas(conn)?;

    if !ramas.contains_key(&id_arbol) {
        return Ok(None);
    }

    Ok(cadena_rama(&ramas, id_arbol)
        .map(|cadena| RamaBuscada { id_arbol, ruta: ruta_rama(&ramas, &cadena) }))
}

//
// Todas las ramas: ID_ARBOL -> (ID_PADRE, nombre).
//
type Ramas = HashMap<i64, (Option<i64>, String)>;

fn leer_ramas(conn: &Connection) -> Result<Ramas, Box<dyn std::error::Error>> {
    let mut stmt = conn.prepare("SELECT ID_ARBOL, ID_PADRE, TEXTO_RAMA FROM TB_ARBOL")?;

    let ramas = stmt
        .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
        .collect::<Result<_, _>>()?;

    Ok(ramas)
}

//
// La rama `id` y sus antecesores, de ella hacia 'root'
// (con un límite por si hubiese un ciclo). None si está
// en la papelera.
//
fn cadena_rama(ramas: &Ramas, id: i64) -> Option<Vec<i64>> {
    let mut cadena: Vec<i64> = vec![id];
    let mut actual = id;

    while let Some(Some(padre)) = ramas.get(&actual).map(|rama| rama.0) {
        if cadena.len() > ramas.len() {
            break;
        }
        cadena.push(padre);
        actual = padre;
    }

    (!cadena.contains(&ID_ARBOL_ELIMINADAS)).then_some(cadena)
}

//
// Ruta para mostrar: de la primera rama bajo 'root' hasta
// ella, sin 'root' ("Linux/Comandos"); la de 'root' es
// "root".
//
fn ruta_rama(ramas: &Ramas, cadena: &[i64]) -> String {
    if cadena.len() == 1 {
        return ramas[&cadena[0]].1.clone();
    }

    cadena
        .iter()
        .rev()
        .filter(|&&id| id != ID_ARBOL_ROOT)
        .map(|id| ramas[id].1.as_str())
        .collect::<Vec<_>>()
        .join(&std::path::MAIN_SEPARATOR.to_string())
}

// ======================================================
// Importa el fichero `ruta` (exportado con Ctrl + e, ver
// exportar_rama) dentro de la rama `id_destino`: crea la
// rama con todo su contenido, con ID nuevos y
// conservando iconos, estado (contraída o no) y fechas
// de las notas. Los nombres pueden repetirse. Si el
// fichero es de 'root' ("raiz": true), se crea una rama
// con el nombre del fichero sin la extensión (con el
// icono de las ramas nuevas, abierta) y su contenido va
// dentro. El destino no puede ser
// 'Eliminadas' ni estar en ella. Todo en una única
// transacción: o se importa entero o nada.
//
// Devuelve la rama creada, su nombre y cuántas ramas
// (contando ella) y notas se han creado.
// ======================================================

pub struct RamaImportada {
    pub id_arbol: i64,
    pub nombre: String,
    pub ramas: usize,
    pub notas: usize,
}

pub fn importar_rama(
    ruta: &std::path::Path,
    id_destino: i64,
) -> Result<RamaImportada, Box<dyn std::error::Error>> {

    let texto = std::fs::read_to_string(ruta)
        .map_err(|e| format!("no se puede leer el fichero ({})", e))?;

    let raiz: serde_json::Value = serde_json::from_str(&texto)
        .map_err(|_| "el fichero no es un JSON válido")?;

    if raiz.get("programa").and_then(|v| v.as_str()) != Some(config::AJUSTES_PROGRAMA)
        || raiz.get("contenido").and_then(|v| v.as_str()) != Some(EXPORTAR_CONTENIDO_RAMA)
    {
        return Err("el fichero no es una rama exportada de san".into());
    }

    let rama = raiz
        .get("rama")
        .filter(|v| v.is_object())
        .ok_or("el fichero no tiene ninguna rama")?;

    let es_raiz = raiz.get("raiz").and_then(|v| v.as_bool()).unwrap_or(false);

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let existe: bool = tx.query_row(
        "SELECT COUNT(*) > 0 FROM TB_ARBOL WHERE ID_ARBOL = ?1",
        [id_destino],
        |row| row.get(0),
    )?;

    if !existe {
        return Err("la rama de destino ya no existe".into());
    }

    let en_papelera: bool = tx.query_row(
        "
        WITH RECURSIVE ANTECESORES(ID) AS (
            SELECT ?1
            UNION
            SELECT A.ID_PADRE
            FROM TB_ARBOL A
            JOIN ANTECESORES X ON A.ID_ARBOL = X.ID
            WHERE A.ID_PADRE IS NOT NULL
        )
        SELECT COUNT(*) > 0 FROM ANTECESORES WHERE ID = ?2
        ",
        (id_destino, ID_ARBOL_ELIMINADAS),
        |row| row.get(0),
    )?;

    if en_papelera {
        return Err("no se puede importar en la papelera".into());
    }

    let fecha = database::fecha_actual(&tx)?;

    let mut resultado = RamaImportada {
        id_arbol: id_destino,
        nombre: texto_json(rama, "nombre"),
        ramas: 0,
        notas: 0,
    };

    if es_raiz {
        //
        // "Copia.san.json" -> rama "Copia".
        //
        let nombre = database::nombre_fichero(ruta)
            .strip_suffix(config::RAMA_EXTENSION)
            .unwrap_or_default()
            .trim()
            .to_string();

        if nombre.is_empty() {
            return Err("el fichero no tiene nombre".into());
        }

        tx.execute(
            "INSERT INTO TB_ARBOL (ID_PADRE, ICONO_RAMA, TEXTO_RAMA) VALUES (?1, ?2, ?3)",
            (id_destino, config::ICONO_RAMA_NUEVA, &nombre),
        )?;

        resultado.id_arbol = tx.last_insert_rowid();
        resultado.nombre = nombre;
        resultado.ramas += 1;

        importar_contenido(&tx, rama, resultado.id_arbol, &fecha, &mut resultado)?;
    } else {
        resultado.id_arbol = importar_json(&tx, rama, id_destino, &fecha, &mut resultado)?;
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(resultado)
}

// Texto de `clave` en `valor`, o "" si no está.
fn texto_json(valor: &serde_json::Value, clave: &str) -> String {
    valor
        .get(clave)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

//
// Crea la rama `rama` (del JSON) colgando de `id_padre`
// y, dentro, su contenido. Devuelve su ID_ARBOL. Sin
// nombre no vale; un icono que no vale pasa a ser el de
// las ramas nuevas.
//
fn importar_json(
    tx: &Connection,
    rama: &serde_json::Value,
    id_padre: i64,
    fecha: &str,
    resultado: &mut RamaImportada,
) -> Result<i64, Box<dyn std::error::Error>> {

    let nombre = texto_json(rama, "nombre").trim().to_string();

    if nombre.is_empty() {
        return Err("hay una rama sin nombre".into());
    }

    let icono = normalizar_icono(&texto_json(rama, "icono"))
        .unwrap_or_else(|| config::ICONO_RAMA_NUEVA.to_string());

    let contraida = rama.get("contraida").and_then(|v| v.as_bool()).unwrap_or(false);

    tx.execute(
        "
        INSERT INTO TB_ARBOL
        (
            ID_PADRE,
            ICONO_RAMA,
            TEXTO_RAMA,
            ESTADO_RAMA
        )
        VALUES
        (
            ?1,
            ?2,
            ?3,
            ?4
        )
        ",
        (id_padre, &icono, &nombre, contraida as i64),
    )?;

    let id_arbol = tx.last_insert_rowid();

    resultado.ramas += 1;

    importar_contenido(tx, rama, id_arbol, fecha, resultado)?;

    Ok(id_arbol)
}

//
// Notas y ramas hijas de `rama` (del JSON) dentro de
// `id_arbol`. Una nota sin título no vale; sin fechas,
// lleva la de ahora.
//
fn importar_contenido(
    tx: &Connection,
    rama: &serde_json::Value,
    id_arbol: i64,
    fecha: &str,
    resultado: &mut RamaImportada,
) -> Result<(), Box<dyn std::error::Error>> {

    let lista = |clave: &str| -> Vec<serde_json::Value> {
        rama.get(clave)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    };

    for nota in lista("notas") {
        let titulo = texto_json(&nota, "titulo").trim().to_string();

        if titulo.is_empty() {
            return Err("hay una nota sin título".into());
        }

        let fecha_de = |clave: &str| {
            let valor = texto_json(&nota, clave);
            if valor.is_empty() { fecha.to_string() } else { valor }
        };

        tx.execute(
            "
            INSERT INTO TB_NOTAS
            (
                ID_ARBOL,
                TITULO_NOTA,
                TEXTO_NOTA,
                FECHA_CREADA_NOTA,
                FECHA_MODIFICADA_NOTA
            )
            VALUES
            (
                ?1,
                ?2,
                ?3,
                ?4,
                ?5
            )
            ",
            (
                id_arbol,
                &titulo,
                texto_json(&nota, "texto"),
                fecha_de("creada"),
                fecha_de("modificada"),
            ),
        )?;

        resultado.notas += 1;
    }

    for hija in lista("ramas") {
        importar_json(tx, &hija, id_arbol, fecha, resultado)?;
    }

    Ok(())
}

// ======================================================
// Inserta una nota nueva en la rama `id_arbol` y devuelve
// su ID_NOTA. Las dos fechas son la fecha y hora actuales
// ("dd.mm.yyyy hh:mm"). La rama debe existir y no estar
// en 'Eliminadas'. Marca ULTIMA_ACTUALIZACION_DB.
// ======================================================

pub fn insertar_nota(
    id_arbol: i64,
    titulo: &str,
    texto: &str,
) -> Result<i64, Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let en_papelera: Option<bool> = tx.query_row(
        "
        WITH RECURSIVE ANTECESORES(ID) AS (
            SELECT ?1
            UNION
            SELECT A.ID_PADRE
            FROM TB_ARBOL A
            JOIN ANTECESORES X ON A.ID_ARBOL = X.ID
            WHERE A.ID_PADRE IS NOT NULL
        )
        SELECT
            CASE
                WHEN (SELECT COUNT(*) FROM TB_ARBOL WHERE ID_ARBOL = ?1) = 0
                THEN NULL
                ELSE (SELECT COUNT(*) > 0 FROM ANTECESORES WHERE ID = ?2)
            END
        ",
        (id_arbol, ID_ARBOL_ELIMINADAS),
        |row| row.get(0),
    )?;

    match en_papelera {
        None => return Err("la rama ya no existe".into()),
        Some(true) => return Err("no se pueden añadir notas en la papelera".into()),
        Some(false) => {}
    }

    tx.execute(
        "
        INSERT INTO TB_NOTAS
        (
            ID_ARBOL,
            TITULO_NOTA,
            TEXTO_NOTA,
            FECHA_CREADA_NOTA,
            FECHA_MODIFICADA_NOTA
        )
        VALUES
        (
            ?1,
            ?2,
            ?3,
            strftime('%d.%m.%Y %H:%M', 'now', 'localtime'),
            strftime('%d.%m.%Y %H:%M', 'now', 'localtime')
        )
        ",
        (id_arbol, titulo, texto),
    )?;

    let id_nota = tx.last_insert_rowid();

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(id_nota)
}

// ======================================================
// Mueve las notas `ids_notas` (una con Ctrl + t, varias
// con Shift + t) a la rama `id_destino`, todas en una
// transacción. El destino debe existir y no estar en
// 'Eliminadas' (ni ser ella). Marca
// ULTIMA_ACTUALIZACION_DB.
// ======================================================

pub fn mover_notas(
    ids_notas: &[i64],
    id_destino: i64,
) -> Result<(), Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let existe: bool = tx.query_row(
        "SELECT COUNT(*) > 0 FROM TB_ARBOL WHERE ID_ARBOL = ?1",
        [id_destino],
        |row| row.get(0),
    )?;

    if !existe {
        return Err("la rama de destino ya no existe".into());
    }

    //
    // Antecesores del destino (incluido él mismo): ninguno
    // puede ser 'Eliminadas'.
    //
    let prohibido: bool = tx.query_row(
        "
        WITH RECURSIVE ANTECESORES(ID) AS (
            SELECT ?1
            UNION
            SELECT A.ID_PADRE
            FROM TB_ARBOL A
            JOIN ANTECESORES X ON A.ID_ARBOL = X.ID
            WHERE A.ID_PADRE IS NOT NULL
        )
        SELECT COUNT(*) > 0
        FROM ANTECESORES
        WHERE ID = ?2
        ",
        (id_destino, ID_ARBOL_ELIMINADAS),
        |row| row.get(0),
    )?;

    if prohibido {
        return Err("destino no válido".into());
    }

    for &id_nota in ids_notas {

        let cambiadas = tx.execute(
            "
            UPDATE TB_NOTAS
            SET ID_ARBOL = ?1
            WHERE ID_NOTA = ?2
            ",
            (id_destino, id_nota),
        )?;

        if cambiadas != 1 {
            return Err("la nota ya no existe".into());
        }
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

// ======================================================
// Duplica las notas `ids_notas` (Shift + d) en la rama
// `id_destino` (la suya u otra), todas en una transacción y en
// ese orden. Cada copia lleva "(Copia) " delante del
// título (PREFIJO_COPIA), el mismo texto y la fecha y hora actuales (como
// insertar_nota). El destino debe existir y no estar en
// 'Eliminadas'. Devuelve los ID_NOTA de las copias.
// Marca ULTIMA_ACTUALIZACION_DB.
// ======================================================

pub fn duplicar_notas(
    ids_notas: &[i64],
    id_destino: i64,
) -> Result<Vec<i64>, Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let en_papelera: Option<bool> = tx.query_row(
        "
        WITH RECURSIVE ANTECESORES(ID) AS (
            SELECT ?1
            UNION
            SELECT A.ID_PADRE
            FROM TB_ARBOL A
            JOIN ANTECESORES X ON A.ID_ARBOL = X.ID
            WHERE A.ID_PADRE IS NOT NULL
        )
        SELECT
            CASE
                WHEN (SELECT COUNT(*) FROM TB_ARBOL WHERE ID_ARBOL = ?1) = 0
                THEN NULL
                ELSE (SELECT COUNT(*) > 0 FROM ANTECESORES WHERE ID = ?2)
            END
        ",
        (id_destino, ID_ARBOL_ELIMINADAS),
        |row| row.get(0),
    )?;

    match en_papelera {
        None => return Err("la rama de destino ya no existe".into()),
        Some(true) => return Err("no se pueden duplicar notas en la papelera".into()),
        Some(false) => {}
    }

    let mut copias = Vec::with_capacity(ids_notas.len());

    for &id_nota in ids_notas {

        let insertadas = tx.execute(
            "
            INSERT INTO TB_NOTAS
            (
                ID_ARBOL,
                TITULO_NOTA,
                TEXTO_NOTA,
                FECHA_CREADA_NOTA,
                FECHA_MODIFICADA_NOTA
            )
            SELECT
                ?1,
                ?3 || TITULO_NOTA,
                TEXTO_NOTA,
                strftime('%d.%m.%Y %H:%M', 'now', 'localtime'),
                strftime('%d.%m.%Y %H:%M', 'now', 'localtime')
            FROM TB_NOTAS
            WHERE ID_NOTA = ?2
            ",
            (id_destino, id_nota, crate::config::PREFIJO_COPIA),
        )?;

        if insertadas != 1 {
            return Err("la nota ya no existe".into());
        }

        copias.push(tx.last_insert_rowid());
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(copias)
}

// ======================================================
// Guarda el título y el texto de la nota `id_nota`
// (Editar nota) y pone FECHA_MODIFICADA_NOTA a la fecha y
// hora actuales. Marca ULTIMA_ACTUALIZACION_DB.
// ======================================================

pub fn modificar_nota(
    id_nota: i64,
    titulo: &str,
    texto: &str,
) -> Result<(), Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let cambiadas = tx.execute(
        "
        UPDATE TB_NOTAS
        SET TITULO_NOTA = ?2,
            TEXTO_NOTA = ?3,
            FECHA_MODIFICADA_NOTA = strftime('%d.%m.%Y %H:%M', 'now', 'localtime')
        WHERE ID_NOTA = ?1
        ",
        (id_nota, titulo, texto),
    )?;

    if cambiadas != 1 {
        return Err("la nota ya no existe".into());
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

// ======================================================
// Editar título (Ctrl + r en el panel Notas): cambia solo
// el título de la nota y su fecha de modificación. Marca
// ULTIMA_ACTUALIZACION_DB.
// ======================================================

pub fn renombrar_nota(
    id_nota: i64,
    titulo: &str,
) -> Result<(), Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let cambiadas = tx.execute(
        "
        UPDATE TB_NOTAS
        SET TITULO_NOTA = ?2,
            FECHA_MODIFICADA_NOTA = strftime('%d.%m.%Y %H:%M', 'now', 'localtime')
        WHERE ID_NOTA = ?1
        ",
        (id_nota, titulo),
    )?;

    if cambiadas != 1 {
        return Err("la nota ya no existe".into());
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

// ======================================================
// Eliminar nota (Del en el panel Notas). Fuera de la
// papelera la nota pasa a 'Eliminadas' (que se crea si no
// existe); dentro, se borra de forma permanente. Marca
// ULTIMA_ACTUALIZACION_DB.
// ======================================================

pub fn eliminar_notas(
    ids_notas: &[i64],
) -> Result<(), Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    let id_eliminadas = obtener_o_crear_eliminadas(&tx)?;

    //
    // Todas o ninguna: si alguna ya no existe, no se
    // confirma la transacción.
    //
    for &id_nota in ids_notas {

        let cambiadas = tx.execute(
            "
            UPDATE TB_NOTAS
            SET ID_ARBOL = ?1
            WHERE ID_NOTA = ?2
            ",
            (id_eliminadas, id_nota),
        )?;

        if cambiadas != 1 {
            return Err("la nota ya no existe".into());
        }
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

pub fn borrar_notas_permanente(
    ids_notas: &[i64],
) -> Result<(), Box<dyn std::error::Error>> {

    let mut conn = database::abrir_conexion()?;

    let tx = conn.transaction()?;

    for &id_nota in ids_notas {

        let borradas = tx.execute(
            "DELETE FROM TB_NOTAS WHERE ID_NOTA = ?1",
            [id_nota],
        )?;

        if borradas != 1 {
            return Err("la nota ya no existe".into());
        }
    }

    database::marcar_actualizacion(&tx)?;

    tx.commit()?;

    Ok(())
}

// ======================================================
// Normaliza un código de icono escrito por el usuario al
// formato "U+XXXX" (mayúsculas). Acepta "u+1f4c2" o
// "1F4C2". Devuelve None si no es un carácter válido.
// ======================================================

pub fn normalizar_icono(
    valor: &str,
) -> Option<String> {

    let valor = valor.trim().to_uppercase();

    let codigo = valor
        .strip_prefix("U+")
        .unwrap_or(&valor);

    if codigo.is_empty()
        || codigo.len() > 6
        || !codigo.chars().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }

    let numero = u32::from_str_radix(codigo, 16).ok()?;

    let caracter = char::from_u32(numero)?;

    //
    // Los caracteres de control (U+0000 a U+001F, etc.)
    // no se ven y descolocarían el árbol.
    //
    if caracter.is_control() {
        return None;
    }

    Some(format!("U+{}", codigo))
}

fn construir(
    hijos: &HashMap<Option<i64>, Vec<Rama>>,
    padre: Option<i64>,
    prefijo: String,
    es_raiz: bool,
    nivel: usize,
    en_eliminadas: bool,
    visitados: &mut HashSet<i64>,
    salida: &mut Vec<NodoArbol>,
) {

    if let Some(lista) = hijos.get(&padre) {

        let total = lista.len();

        for (indice, rama) in lista.iter().enumerate() {

            //
            // Protección contra ciclos (una rama que acaba
            // siendo su propia antecesora): se ignora.
            //
            if !visitados.insert(rama.id_arbol) {
                continue;
            }

            let ultimo =
                indice + 1 == total;

            let prefijo_nodo =
                if es_raiz {

                    String::new()

                } else if ultimo {

                    format!(
                        "{}└─",
                        prefijo
                    )

                } else {

                    format!(
                        "{}├─",
                        prefijo
                    )
                };

            let posicion = salida.len();

            salida.push(
                NodoArbol {
                    id_arbol: rama.id_arbol,
                    nivel,
                    tiene_hijos: false,
                    es_eliminadas: es_eliminadas(rama),
                    en_eliminadas,
                    prefijo: prefijo_nodo,
                    icono: rama.icono.clone(),
                    texto: rama.texto.clone(),
                    total_notas: rama.total_notas,
                }
            );

            let nuevo_prefijo =
                if es_raiz {

                    String::new()

                } else if ultimo {

                    format!(
                        "{}   ",
                        prefijo
                    )

                } else {

                    format!(
                        "{}│  ",
                        prefijo
                    )
                };

            construir(
                hijos,
                Some(rama.id_arbol),
                nuevo_prefijo,
                false,
                nivel + 1,
                en_eliminadas || es_eliminadas(rama),
                visitados,
                salida,
            );

            //
            // Tiene hijos si la recursión ha añadido algún
            // nodo (las ramas ignoradas por ciclo no cuentan).
            //
            salida[posicion].tiene_hijos =
                salida.len() > posicion + 1;
        }
    }
}

// ======================================================
// Recorta `texto` para que ocupe como máximo `ancho`
// columnas, terminando en "…" si no cabe entero. Se mide
// en columnas, no en caracteres: un emoji ocupa dos.
// ======================================================

pub fn recortar(
    texto: &str,
    ancho: usize,
) -> String {

    if texto.width() <= ancho {
        return texto.to_string();
    }

    if ancho < ELIPSIS.width() {
        return String::new();
    }

    let limite = ancho - ELIPSIS.width();

    let mut resultado = String::new();
    let mut usado = 0;

    for c in texto.chars() {

        let ancho_c = c.width().unwrap_or(0);

        if usado + ancho_c > limite {
            break;
        }

        usado += ancho_c;
        resultado.push(c);
    }

    resultado.push_str(ELIPSIS);

    resultado
}

pub fn unicode_a_caracter(
    valor: &str
) -> String {

    if let Some(codigo) =
        valor.strip_prefix("U+")
    {
        if let Ok(v) =
            u32::from_str_radix(
                codigo,
                16
            )
        {
            if let Some(c) =
                char::from_u32(v)
            {
                return c.to_string();
            }
        }
    }

    "?".to_string()
}

// ======================================================
// Estado contraída / expandida de las ramas
// (TB_ARBOL.ESTADO_RAMA), para conservarlo entre
// sesiones.
// ======================================================

// ID_ARBOL de las ramas guardadas como contraídas.
pub fn leer_contraidas() -> Result<HashSet<i64>, Box<dyn std::error::Error>> {

    let conn = database::abrir_conexion()?;

    let mut stmt = conn.prepare(
        "
        SELECT ID_ARBOL
        FROM TB_ARBOL
        WHERE ESTADO_RAMA = ?1
        "
    )?;

    let contraidas = stmt
        .query_map([ESTADO_RAMA_CONTRAIDA], |row| row.get(0))?
        .collect::<Result<_, _>>()?;

    Ok(contraidas)
}

pub fn guardar_estado_rama(
    id_arbol: i64,
    contraida: bool,
) -> Result<(), Box<dyn std::error::Error>> {

    let conn = database::abrir_conexion()?;

    let estado = if contraida {
        ESTADO_RAMA_CONTRAIDA
    } else {
        ESTADO_RAMA_EXPANDIDA
    };

    conn.execute(
        "
        UPDATE TB_ARBOL
        SET ESTADO_RAMA = ?2
        WHERE ID_ARBOL = ?1
        ",
        (id_arbol, estado),
    )?;

    Ok(())
}

// ======================================================
// Búsqueda (F8): notas de toda la base, también las de
// 'Eliminadas', cuyo título contiene `texto` sin
// distinguir mayúsculas, minúsculas ni acentos (ver
// normalizar_busqueda). Ordenadas por título e ID_NOTA.
// ======================================================

pub struct NotaEncontrada {
    pub id_arbol: i64,
    pub nota: Nota,
}

pub fn buscar_notas(
    texto: &str,
) -> Result<Vec<NotaEncontrada>, Box<dyn std::error::Error>> {

    let buscado = normalizar_busqueda(texto.trim());

    let conn = database::abrir_conexion()?;

    let mut stmt = conn.prepare(
        "
        SELECT
            ID_ARBOL,
            ID_NOTA,
            TITULO_NOTA,
            FECHA_CREADA_NOTA,
            FECHA_MODIFICADA_NOTA
        FROM TB_NOTAS
        ORDER BY TITULO_NOTA COLLATE NOCASE, ID_NOTA
        ",
    )?;

    let notas = stmt
        .query_map([], |row| {

            let titulo: String = row.get(2)?;
            let creada: String = row.get(3)?;
            let modificada: Option<String> = row.get(4)?;

            Ok(NotaEncontrada {
                id_arbol: row.get(0)?,
                nota: Nota {
                    id_nota: row.get(1)?,
                    titulo: titulo.trim().to_string(),
                    creada: creada.trim().to_string(),
                    modificada: modificada.unwrap_or_default().trim().to_string(),
                },
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(notas
        .into_iter()
        .filter(|encontrada| normalizar_busqueda(&encontrada.nota.titulo).contains(&buscado))
        .collect())
}

//
// Minúsculas y sin acentos ni diéresis ("Camión" ->
// "camion"). La ñ se queda como está: es una letra, no
// un acento.
//
pub fn normalizar_busqueda(texto: &str) -> String {
    texto
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ç' => 'c',
            _ => c,
        })
        .collect()
}
