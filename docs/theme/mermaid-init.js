// Render ```mermaid fenced blocks as diagrams.
//
// mdBook has no native mermaid support and emits the fence as a highlighted
// code block. Rather than depend on the mdbook-mermaid preprocessor (which
// vendors a megabyte of JavaScript into the repository), convert those blocks
// here and load mermaid from a CDN. If the script fails to load — offline
// build, blocked CDN — the diagram source stays visible as code, which still
// reads.

(function () {
    "use strict";

    var MERMAID_URL =
        "https://cdn.jsdelivr.net/npm/mermaid@11.4.1/dist/mermaid.min.js";

    var blocks = document.querySelectorAll("pre code.language-mermaid");
    if (blocks.length === 0) {
        return;
    }

    // Replace each <pre><code class="language-mermaid"> with a plain div
    // holding the same text. mdBook's copy buttons and syntax highlighting go
    // with the element they were attached to.
    var diagrams = [];
    Array.prototype.forEach.call(blocks, function (code) {
        var pre = code.closest("pre");
        if (!pre) {
            return;
        }
        var div = document.createElement("div");
        div.className = "mermaid";
        div.textContent = code.textContent;
        pre.replaceWith(div);
        diagrams.push({ el: div, source: code.textContent });
    });

    if (diagrams.length === 0) {
        return;
    }

    function isDark() {
        // mdBook stamps the active theme as a class on <html>.
        return /\b(coal|navy|ayu)\b/.test(document.documentElement.className);
    }

    function render() {
        if (!window.mermaid) {
            return;
        }
        // Re-rendering needs the original source back: mermaid replaces the
        // element's content with an <svg> on the first pass.
        diagrams.forEach(function (d) {
            d.el.textContent = d.source;
            d.el.removeAttribute("data-processed");
        });
        var dark = isDark();
        window.mermaid.initialize({
            startOnLoad: false,
            securityLevel: "strict",
            // Match the book's accent ramp rather than mermaid's defaults, so
            // diagrams read as part of the page instead of pasted into it.
            theme: "base",
            fontFamily: '"Inter", system-ui, -apple-system, "Segoe UI", sans-serif',
            themeVariables: dark
                ? {
                      background: "#12131c",
                      primaryColor: "#241d1c",
                      primaryTextColor: "#eceef3",
                      primaryBorderColor: "#ff7a3d",
                      secondaryColor: "#161722",
                      tertiaryColor: "#12131c",
                      lineColor: "#5a4a43",
                      textColor: "#c9ccd6",
                      fontSize: "14px",
                  }
                : {
                      background: "#ffffff",
                      primaryColor: "#fff4e8",
                      primaryTextColor: "#0d0e14",
                      primaryBorderColor: "#ff8a3d",
                      secondaryColor: "#f6f7fa",
                      tertiaryColor: "#ffffff",
                      lineColor: "#d3b7a4",
                      textColor: "#2b2d38",
                      fontSize: "14px",
                  },
            flowchart: { curve: "basis", useMaxWidth: false, padding: 14 },
        });
        window.mermaid
            .run({
                nodes: diagrams.map(function (d) {
                    return d.el;
                }),
            })
            .catch(function () {
                // Leave the source text in place.
            });
    }

    var script = document.createElement("script");
    script.src = MERMAID_URL;
    script.async = true;
    script.onload = function () {
        render();

        // mdBook's theme picker swaps the class on <html> without reloading,
        // so re-render to match.
        if (typeof MutationObserver === "function") {
            var wasDark = isDark();
            new MutationObserver(function () {
                if (isDark() !== wasDark) {
                    wasDark = isDark();
                    render();
                }
            }).observe(document.documentElement, {
                attributes: true,
                attributeFilter: ["class"],
            });
        }
    };
    document.head.appendChild(script);
})();
