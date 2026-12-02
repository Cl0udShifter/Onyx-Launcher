import { useMemo } from "react";
import { api } from "../lib/api";

interface SanitizedHtmlBodyProps {
  html: string;
}

const ALLOWED_TAGS = new Set([
  "p",
  "br",
  "strong",
  "b",
  "em",
  "i",
  "u",
  "code",
  "pre",
  "ul",
  "ol",
  "li",
  "h1",
  "h2",
  "h3",
  "h4",
  "blockquote",
  "a",
  "img",
  "hr",
  "span",
  "div",
]);

function sanitizeHtml(rawHtml: string): string {
  if (!rawHtml.trim()) return "";
  try {
    const parser = new DOMParser();
    const doc = parser.parseFromString(rawHtml, "text/html");

    const walk = (node: Node) => {
      const children = Array.from(node.childNodes);
      for (const child of children) {
        if (child.nodeType === Node.ELEMENT_NODE) {
          const el = child as HTMLElement;
          const tag = el.tagName.toLowerCase();
          if (tag === "script" || tag === "style" || tag === "iframe" || tag === "object" || tag === "embed") {
            el.remove();
            continue;
          }
          if (!ALLOWED_TAGS.has(tag)) {
            walk(el);
            const parent = el.parentNode;
            if (parent) {
              while (el.firstChild) parent.insertBefore(el.firstChild, el);
              el.remove();
            }
            continue;
          }
          for (const attr of Array.from(el.attributes)) {
            const name = attr.name.toLowerCase();
            if (name.startsWith("on") || name === "style") {
              el.removeAttribute(attr.name);
              continue;
            }
            if (tag === "a" && name === "href") {
              const val = attr.value.trim();
              if (!/^https?:\/\//i.test(val)) {
                el.removeAttribute(attr.name);
              } else {
                el.setAttribute("target", "_blank");
                el.setAttribute("rel", "noreferrer noopener");
              }
              continue;
            }
            if (tag === "img" && (name === "src" || name === "alt")) {
              if (name === "src" && !/^https?:\/\//i.test(attr.value.trim())) {
                el.removeAttribute(attr.name);
              }
              continue;
            }
            el.removeAttribute(attr.name);
          }
          walk(el);
        }
      }
    };

    walk(doc.body);
    return doc.body.innerHTML;
  } catch {
    return "";
  }
}

export function SanitizedHtmlBody({ html }: SanitizedHtmlBodyProps) {
  const clean = useMemo(() => sanitizeHtml(html), [html]);

  if (!clean) {
    return <p className="text-xs text-onyx-muted">Sem descricao disponivel.</p>;
  }

  return (
    <div
      onClick={(e) => {
        const target = e.target as HTMLElement | null;
        const anchor = target?.closest("a");
        if (anchor && anchor.href && /^https?:\/\//i.test(anchor.href)) {
          e.preventDefault();
          api.openExternalUrl(anchor.href).catch(() => {});
        }
      }}
      className="onyx-markdown space-y-2.5 text-xs leading-relaxed text-onyx-secondary [&_a]:text-onyx-accent [&_a]:underline [&_h1]:text-sm [&_h1]:font-semibold [&_h1]:text-onyx-ink [&_h2]:text-xs [&_h2]:font-semibold [&_h2]:text-onyx-ink [&_h3]:text-xs [&_h3]:font-semibold [&_h3]:text-onyx-ink [&_img]:max-w-full [&_img]:rounded-lg [&_li]:ml-4 [&_li]:list-disc [&_pre]:overflow-x-auto [&_pre]:rounded-lg [&_pre]:bg-onyx-canvas [&_pre]:p-2.5"
      dangerouslySetInnerHTML={{ __html: clean }}
    />
  );
}
