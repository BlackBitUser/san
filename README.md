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

- **Tres paneles**: la estructura de ramas, las notas de la rama y la nota.
- **Ramas** con su propio icono, que se pueden añadir, editar, trasladar,
  duplicar y eliminar.
- **Notas** con un editor sencillo (selección, portapapeles, deshacer) y
  fechas de creación y de modificación.
- **Selección múltiple** de notas para moverlas, duplicarlas o eliminarlas.
- **Papelera** (*Eliminadas*) para recuperar lo borrado.
- **Búsqueda** en todas las notas (F8).
- **Ajustes** por almacén: descripción, tamaño de los paneles y colores, que
  se pueden exportar e importar.
- **Ayuda** en cada panel con `Ctrl + a`.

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

```
san --help       Display this help.
san --ayuda      Muestra esta ayuda.
san              Inicia 'san' en su ruta por defecto.
san .            Inicia 'san' en la ruta en curso.
san --rutadb     Inicia 'san' en la ruta indicada.
                 san --rutadb=/ruta_completa/carpeta_elegida/
san --ficherodb  Inicia 'san' abriendo el fichero indicado de la ruta indicada.
                 san --ficherodb=/ruta_completa/carpeta_elegida/fichero_elegido.db
san --arboldb    Dibuja en la terminal la estructura de las ramas.
                 san --arboldb=/ruta_completa/carpeta_elegida/fichero_elegido.db
                 san --arboldb=fichero_elegido.db
```

![La nota de Leeme.db con los parámetros que acepta san](capturas/parametros.png)

## Capturas

**Ajustes: colores de los paneles**

![Ajustes: menú de colores](capturas/ajustes-colores.png)

**Ajustes: exportar e importar la configuración**

![Ajustes: exportar la configuración](capturas/exportar-ajustes.png)

## Leeme.db

El fichero [`Leeme.db`](Leeme.db) es un almacén de notas que explica `san`
con más detalle. Cópialo a tu carpeta de `san` y ábrelo con `Ctrl + o`.

## Aviso

Si algo no va bien, prueba antes en otra terminal: no todas dejan pasar las
mismas combinaciones de teclas.

## Agradecimientos

A Linus Torvalds y a todas las personas que hacen posible el mundo Linux.

El código está escrito al 100 % con IA: Claude (Opus 5.5), de Anthropic.

## Licencia

[GNU GPLv3](LICENSE)
