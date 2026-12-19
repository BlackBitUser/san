# san — Simple Árbol de Notas

Un árbol de notas para la terminal, hecho en Rust con [ratatui](https://ratatui.rs)
y SQLite.

Las notas se organizan en ramas, como en un árbol de carpetas, y cada almacén
de notas es un único fichero SQLite (`.db`) que puedes copiar, llevarte contigo
o subir a la nube.

> **Solo 64 bits:** Linux x86-64 y Windows x86-64.

![san al iniciar: el panel de la estructura y los paneles de notas](capturas/inicio.png)

## Por qué

Hace tiempo que uso CherryTree, pero cada vez paso más tiempo en la terminal y
no encontraba nada parecido que me convenciera. Así que, con la ayuda de la IA,
hice esto.

Al guardar las notas en SQLite, se pueden explorar con cualquier herramienta
(por ejemplo, *DB Browser for SQLite*) o consultar desde [Nushell](https://www.nushell.sh).

## Qué hace

- Guarda tus notas.

## Instalación

Descarga el programa desde [Releases](../../releases).

### Linux

```sh
chmod +x san
sudo cp san /usr/bin/
```

Necesita glibc 2.39 o superior (Ubuntu 24.04, Debian 13 o equivalentes).

### Desde el código

```sh
cargo build --release
```

## Uso

Sin parámetros, `san` trabaja con los ficheros de su carpeta por defecto, que
crea si no existe:

- Linux: `/home/<tu_usuario>/san/`
- Windows: `C:\Users\<tu_usuario>\san\`

![La nota de Leeme.db con los parámetros que acepta san](capturas/parametros.png)

## Novedades de la v26.12

- **Exportar e importar ramas:** en el panel de la estructura, `Ctrl + e`
  exporta la rama seleccionada (con sus ramas y notas) a un fichero
  `.san.json`, y `Ctrl + l` lo importa dentro de otra rama, en el mismo
  almacén o en otro.
- **Desde la terminal:**
  - `san --ficherodb=notas.db --ramaID=nombre_de_la_rama` devuelve el ID de
    una rama.
  - `san --exportar=notas.db --rama=ID --nombre=fichero` exporta una rama.
  - `san --importar=notas.db --rama=ID --nombre=fichero` la importa (sin
    `--rama`, en `root`).
  - El fichero `.db` se puede indicar con su ruta completa o solo con su
    nombre si está en la carpeta en curso.
- **Vista de la nota en solo lectura:** con cursor, selección y `Ctrl + c`
  (sin selección copia la nota entera). `Enter` abre el editor con el cursor
  en el mismo sitio.
- **Atajos de teclado en un único fichero:** si quieres cambiarlos, edita
  [`src/teclas.rs`](src/teclas.rs) y vuelve a compilar.

## Capturas

**Ajustes: colores de los paneles**

![Ajustes: menú de colores](capturas/ajustes-colores.png)

**Ajustes: exportar e importar la configuración**

![Ajustes: exportar la configuración](capturas/exportar-ajustes.png)

## Leeme.db

El fichero [`Leeme.db`](Leeme.db) es un almacén de notas que explica `san`
con más detalle. Cópialo a tu carpeta de `san` y ábrelo con `Ctrl + o`.

## Aviso

Si algo no va bien, prueba antes en otra terminal: no todas admiten las
combinaciones de teclas empleadas. Puedes cambiarlas en
[`src/teclas.rs`](src/teclas.rs).

El código está escrito al 100 % con IA.

## Licencia

[GNU GPLv3](LICENSE)
