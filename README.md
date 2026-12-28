# nu_plugin_diff

[![bun PR 30412, a million rows, in the diff viewer](docs/screenshot.png)](https://largediff-go-brr.ndyg.cross.stream/)

nu_plugin_diff shows a diff in a web page without sending the whole diff to the browser. The plugin keeps the diff in memory on the server. When you scroll past the rows the page holds, the page sends the server its scroll position, and the server answers with the HTML for the rows there, already colored.

Example: [bun PR 30412](https://largediff-go-brr.ndyg.cross.stream/), served by this plugin.

## Try it

[`demo/serve.nu`](demo/serve.nu) serves a diff at `/` (every file in one scroller) and `/one` (a file at a time), and the components from `diff asset`:

```sh
DIFF=changes.patch http-nu --plugin ./target/release/nu_plugin_diff 127.0.0.1:3021 demo/serve.nu
```

## The plugin

[http-nu](https://github.com/cablehead/http-nu) serves the page's requests by calling the plugin from [Nushell](https://www.nushell.sh/):

```nu
let d = diff open changes.patch             # a unified diff, path or text in; returns its handle at once
let d = [{path old new}] | diff open        # or the two sides of each file, diffed here
let d = [{path old new}] | diff open --ignore-whitespace   # lines that differ only in whitespace are the same
$d | diff files                             # [{i path old_path status binary adds dels rows top}]
$d | diff files --html                      # the same, as a tree for <diff-files>
$d | diff window 120000 900                 # the rows around pixel 120000 of the whole diff, as HTML
$d | diff window 0 900 --file src/lib.rs    # the same within one file
$d | diff window 0 900 --fp $fp             # {unchanged: true} if the page already has it
$d | diff changes                           # a tick each time the diff changes
$d | diff info                              # {files rows adds dels loaded ...}
diff stats                                  # {pid handles named loading snapshots}
```

`diff open` reads a patch on a thread of its own and publishes each batch of files as it goes, so a page shows the first files while the rest load; `loaded` turns true when it is done. A handle names the diff (`--name`, `main` by default), and opening again under the name replaces what every handle to it sees. Rows are 20 px and each file has a 40 px header, so a position is a pixel.

`--ignore-whitespace` compares lines as `git diff -w` and GitHub's Hide whitespace do. A line that was only re-indented is a context row, with its new text, and a file with no other change has no rows. It needs the two sides of each file, so it is an error on a patch.

The same diff as plain data, with no HTML:

```nu
diff hunks $old $new                        # [{header old_start old_len new_start new_len rows}]
{old_file: a.rs, new_file: b.rs} | diff hunks   # the same; a missing side is an added or deleted file
open changes.patch | diff hunks             # one record per file: {path old_path status binary adds dels hunks}
$d | diff hunks                             # the same, for a diff already open
```

A row is `{kind, old, new, text, changes}`, kind context, add or delete. A deleted line paired with the added line after it carries `changes`, its words as `{text, emphasized}`.

Syntax colors come from [syntect](https://github.com/trishume/syntect), with the classes of http-nu's `.highlight`, so `.highlight theme` styles them. When the page jumps into the middle of a file, the plugin colors the lines above it first, once, so the colors match a read from the top.

## The components

Two custom elements show a diff. They are plain JavaScript modules with nothing to install:

```html
<diff-files src="/d" for="view"></diff-files>
<diff-file id="view" src="/d"></diff-file>
<diff-file id="view" src="/d" file="src/lib.rs"></diff-file>
```

`<diff-file>` shows one file, or with no `file` every file in one scroller. It asks `{src}/win` for the rows at its scroll position and listens for ticks on `{src}/live`. A browser can't make an element millions of pixels tall, so the scroll area is shorter than the diff. The rows on screen scroll at their real size, and only the distance above and below them is compressed. [nu_plugin_ghostty](https://github.com/cablehead/nu_plugin_ghostty)'s `<ghostty-term>` scrolls the same way.

Within a deleted line and the added line it pairs with, the words that changed are wrapped in `<span class="dw">`, with each run of letters and digits a word and each punctuation mark its own, inside the syntax spans, and `diff.css` darkens them over the line's tint. The pairing and the word diff are the ones `diff hunks` reports. Lines over 1000 bytes, pairs that share less than 40% of their text, and rows past a window's 20 ms of word diffs are drawn without marks.

`<diff-files>` shows the changed files as a tree, from `{src}/files`, with folders before files and counts on every folder. Picking a file gives it to the `<diff-file>` named by `for`, or jumps there when that one shows the whole diff.

The components and their stylesheet are built into the plugin, so a server hands out the ones that match the binary it runs:

```nu
diff assets                                 # [diff-file.js diff-files.js diff.css]
diff asset diff-file.js                     # one of them, as text, to serve
```

## Build

```sh
cargo build --release
```

It is built against Nushell 0.117, for http-nu 0.19.

## License

MIT. See [LICENSE](LICENSE).
