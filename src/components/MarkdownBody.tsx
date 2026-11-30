import ReactMarkdown from "react-markdown";
import rehypeRaw from "rehype-raw";
import rehypeSanitize, { defaultSchema } from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { api } from "../lib/api";

interface MarkdownBodyProps {
  markdown: string;
}

const modrinthSanitizeSchema = {
  ...defaultSchema,
  tagNames: [
    ...(defaultSchema.tagNames ?? []),
    "center",
    "details",
    "summary",
    "figure",
    "figcaption",
    "mark",
    "small",
    "u",
  ],
  attributes: {
    ...defaultSchema.attributes,
    p: [...(defaultSchema.attributes?.p ?? []), "align"],
    div: [...(defaultSchema.attributes?.div ?? []), "align"],
    h1: [...(defaultSchema.attributes?.h1 ?? []), "align"],
    h2: [...(defaultSchema.attributes?.h2 ?? []), "align"],
    h3: [...(defaultSchema.attributes?.h3 ?? []), "align"],
    img: [...(defaultSchema.attributes?.img ?? []), "align", "width", "height"],
    td: [...(defaultSchema.attributes?.td ?? []), "align"],
    th: [...(defaultSchema.attributes?.th ?? []), "align"],
    details: [...(defaultSchema.attributes?.details ?? []), "open"],
  },
};

function alignClass(align?: string): string {
  if (align === "center") return "text-center";
  if (align === "right") return "text-right";
  return "";
}

export function MarkdownBody({ markdown }: MarkdownBodyProps) {
  return (
    <div className="space-y-3 text-[13px] leading-relaxed text-onyx-secondary">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        rehypePlugins={[rehypeRaw, [rehypeSanitize, modrinthSanitizeSchema]]}
        components={{
          h1: ({ children, ...props }) => (
            <h2
              className={`pt-2 text-base font-bold tracking-tight text-onyx-ink ${alignClass((props as { align?: string }).align)}`}
            >
              {children}
            </h2>
          ),
          h2: ({ children, ...props }) => (
            <h3
              className={`border-b border-onyx-border pb-1 pt-3 text-sm font-semibold text-onyx-ink ${alignClass((props as { align?: string }).align)}`}
            >
              {children}
            </h3>
          ),
          h3: ({ children, ...props }) => (
            <h4
              className={`pt-2 text-[13px] font-semibold text-onyx-ink ${alignClass((props as { align?: string }).align)}`}
            >
              {children}
            </h4>
          ),
          p: ({ children, ...props }) => (
            <p
              className={`leading-relaxed text-onyx-secondary ${alignClass((props as { align?: string }).align)}`}
            >
              {children}
            </p>
          ),
          div: ({ children, ...props }) => (
            <div className={alignClass((props as { align?: string }).align)}>{children}</div>
          ),
          ul: ({ children }) => <ul className="list-disc space-y-1 pl-5">{children}</ul>,
          ol: ({ children }) => <ol className="list-decimal space-y-1 pl-5">{children}</ol>,
          li: ({ children }) => <li className="text-onyx-secondary">{children}</li>,
          strong: ({ children }) => <strong className="font-semibold text-onyx-ink">{children}</strong>,
          a: ({ href, children }) => (
            <a
              href={href}
              target="_blank"
              rel="noreferrer"
              onClick={(e) => {
                if (href && (href.startsWith("http://") || href.startsWith("https://"))) {
                  e.preventDefault();
                  api.openExternalUrl(href).catch(() => {});
                }
              }}
              className="font-medium text-onyx-accent underline decoration-onyx-accent/40 underline-offset-2 hover:decoration-onyx-accent [&:has(img)]:mx-1 [&:has(img)]:inline-block [&:has(img)]:no-underline"
            >
              {children}
            </a>
          ),
          blockquote: ({ children }) => (
            <blockquote className="rounded-r-lg border-l-2 border-onyx-accent bg-onyx-surface px-3 py-2 text-xs text-onyx-secondary">
              {children}
            </blockquote>
          ),
          details: ({ children, open }) => (
            <details
              open={open}
              className="rounded-xl border border-onyx-border bg-onyx-surface px-3.5 py-2.5 text-xs"
            >
              {children}
            </details>
          ),
          summary: ({ children }) => (
            <summary className="cursor-pointer font-semibold text-onyx-ink">{children}</summary>
          ),
          code: ({ className, children }) => {
            const isBlock = Boolean(className);
            if (isBlock) {
              return (
                <code className="font-mono-tech block overflow-x-auto rounded-lg border border-onyx-border bg-onyx-console p-3 text-xs text-onyx-ink">
                  {children}
                </code>
              );
            }
            return (
              <code className="font-mono-tech rounded border border-onyx-border bg-onyx-raised px-1.5 py-0.5 text-[11px] text-onyx-ink">
                {children}
              </code>
            );
          },
          pre: ({ children }) => <pre className="m-0">{children}</pre>,
          img: ({ src, alt, width, height }) => (
            <img
              src={src}
              alt={alt ?? ""}
              width={width}
              height={height}
              loading="lazy"
              className="my-1.5 inline-block max-w-full rounded-lg align-middle object-contain"
            />
          ),
          table: ({ children }) => (
            <div className="overflow-x-auto rounded-lg border border-onyx-border">
              <table className="w-full border-collapse text-left text-xs">{children}</table>
            </div>
          ),
          th: ({ children, ...props }) => (
            <th
              className={`border-b border-onyx-border bg-onyx-surface px-3 py-2 font-semibold text-onyx-ink ${alignClass((props as { align?: string }).align)}`}
            >
              {children}
            </th>
          ),
          td: ({ children, ...props }) => (
            <td
              className={`border-b border-onyx-border/60 px-3 py-2 text-onyx-secondary ${alignClass((props as { align?: string }).align)}`}
            >
              {children}
            </td>
          ),
          hr: () => <hr className="border-onyx-border" />,
        }}
      >
        {markdown}
      </ReactMarkdown>
    </div>
  );
}
