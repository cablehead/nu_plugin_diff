# A diff in a page: <diff-files> beside <diff-file>, on the plugin. The
# page holds only the rows near the view.
#
#   DIFF=changes.patch http-nu --plugin ./target/release/nu_plugin_diff 127.0.0.1:3021 demo/serve.nu
#
# /      the whole diff in one scroller; the list jumps within it
# /one   one file at a time; the list picks the file
# /push   as /, with mode=push: one stream per view, rows pushed on it
#
# The components and their stylesheet come from the plugin (`diff asset`),
# so they always match the binary serving the rows.

let d = (diff open $env.DIFF)

# Syntax colors: syntect's GitHub theme, and a dark one for dark mode.
let theme = $"(.highlight theme GitHub)\n@media \(prefers-color-scheme: dark\) {\n(.highlight theme 'Monokai Extended')\n}"

def page [one: bool, mode: string = ""] {
  let first = if $one { $d | diff files | get 0?.path? | default "" } else { null }
  let view = if $one { $"<diff-file id=view src=\"/d\" file=\"($first | str replace -a '"' '&quot;')\"></diff-file>" } else { $"<diff-file id=view src=\"/d\" mode=\"($mode)\"></diff-file>" }
  $"<!doctype html>
<html><head><meta charset=utf-8><meta name=viewport content=\"width=device-width, initial-scale=1\"><title>nu_plugin_diff</title>
<style>($theme)</style>
<link rel=stylesheet href=\"/static/diff.css\">
<script type=module src=\"/static/diff-file.js\"></script>
<script type=module src=\"/static/diff-files.js\"></script>
<style>
html, body { margin: 0; height: 100%; }
body { display: grid; grid-template-columns: minmax\(200px, 320px\) 1fr; }
diff-files { border-right: 1px solid #8884; min-height: 0; }
@media \(max-width: 700px\) { body { grid-template-columns: 1fr; grid-template-rows: 30vh 1fr; } }
</style>
</head><body>
<diff-files src=\"/d\" for=view></diff-files>
($view)
</body></html>"
}

def json-resp [] { to json -r | metadata set { merge {'http.response': {headers: {content-type: "application/json"}}} } }

{|req|
  match $req.path {
    "/" => { page false }
    "/one" => { page true }
    "/push" => { page false "push" }
    "/d/live" => {
      $d | diff changes | each {|c| {event: "tick", data: ($c | to json -r)} } | to sse
    }
    "/d/files" => { $d | diff files --html }
    # mode=push: the view's one stream, and the POSTs that say where it is
    "/d/view" => {
      let q = $req.query
      if $req.method == "POST" {
        $q | .bus pub $"view.($q.id)"
        null | metadata set { merge {'http.response': {status: 204}} }
      } else {
        interleave {
          $d | diff changes | each {|c| {event: "tick", data: ($c | to json -r)} }
        } {
          # WebKit on Linux (libsoup) reads a brotli stream about 8 KB per
          # network arrival and keeps the rest until more bytes come, so a
          # 45-200 KB window would wait for later traffic. A few empty "pad"
          # events after each window, each written on its own a few ms apart,
          # bring the rest through. The page ignores them.
          .bus sub $"view.($q.id)" | each --flatten {|m|
            let v = $m.value
            let w = try {
              $d | diff window ($v.y? | default 0 | into int) ($v.vh? | default 900 | into int) --file ($v.file? | default "") --fp ($v.fp? | default "") --lead ($v.lead? | default 0 | into int)
            } catch {|e| {error: $e.msg} }
            let data = $w | to json -r
            let pads = (($data | str length) / 8192 | math ceil) * 2 + 2
            [{event: "win", data: $data}] | append (1..$pads | each { {event: "pad", data: ""} }) | each {|e|
              if $e.event == "pad" { sleep 3ms }
              $e
            }
          }
        } | to sse
      }
    }
    "/d/win" => {
      let q = $req.query
      try {
        $d | diff window ($q.y? | default 0 | into int) ($q.vh? | default 900 | into int) --file ($q.file? | default "") --fp ($q.fp? | default "") --lead ($q.lead? | default 0 | into int) | json-resp
      } catch {|e| {error: $e.msg} | json-resp }
    }
    _ => {
      let name = $req.path | str replace '/static/' ''
      if ($req.path | str starts-with "/static/") and $name in (diff assets) {
        let ct = if ($name | str ends-with ".js") { "text/javascript" } else { "text/css" }
        diff asset $name | metadata set { merge {'http.response': {headers: {content-type: $ct}}} }
      } else { "not found" | metadata set { merge {'http.response': {status: 404}} } }
    }
  }
}
