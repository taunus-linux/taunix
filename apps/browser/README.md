# taunus-browser

A web browser (one page, address bar, back / forward / reload), and a `WebView` element other Slint apps can embed.

    taunus-browser [URL]

Two binaries:

| Binary | What it is |
|---|---|
| `taunus-browser` | the app: Slint UI plus a small nested Wayland compositor |
| `taunus-webview` | the engine (GTK4 + WebKitGTK), the compositor's only client |

The engine's window is composed into an image shown in Slint; touch, pointer and keys go back to it, and a focused
text field raises the on-screen keyboard. The engine draws in software.

`taunus-webview` is installed with mode 0711, so the kernel keeps it non-dumpable. Only then does `taunus-keyd` give
it the key that protects saved logins.

## Embedding

`ui/webview.slint` (`WebView` element and `WebPage` global), wired with `taunus_browser::bind!`.
Settings uses it for Google sign-in.

| Call | Does | Fails how |
|---|---|---|
| `WebView::new(url)` | starts compositor and engine (`""`: blank page); Slint thread only | `Err(String)` |
| `WebView::new_private(url)` | the same, without the saved logins, forgotten afterwards | `Err(String)` |
| `on_event(f)` | adds a handler for [`Event`](src/view.rs) | page: `Error`, engine: `Fatal` |
| `load`, `reload` | restart the engine if it went away | `Fatal` |
| `back`, `forward`, `stop`, `set_zoom` | sent to the engine | ignored without an engine |

`normalize(input)` is what the address bar means: a URL, a host, or words to search for.

## Debugging

    TAUNUS_WEB_DUMP=/tmp/page.png taunus-browser           # the composed page as a file
    cargo run -p taunus-browser --features shot -- --shot PAGE.png OUT.png [loading]
    cargo test -p taunus-browser -- --ignored              # end to end, needs WebKitGTK 6
