import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";

interface MarkdownBodyProps {
  markdown: string;
}

export function MarkdownBody({ markdown }: MarkdownBodyProps) {
  return (
    <div className="space-y-3 text-[13px] leading-relaxed text-onyx-secondary">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          h1: ({ children }) => (
            <h2 className="pt-2 text-base font-bold tracking-tight text-onyx-ink">{children}</h2>
          ),
          h2: ({ children }) => (
            <h3 className="border-b border-onyx-border pb-1 pt-3 text-sm font-semibold text-onyx-ink">
              {children}
            </h3>
          ),
          h3: ({ children }) => (
            <h4 className="pt-2 text-[13px] font-semibold text-onyx-ink">{children}</h4>
          ),
          p: ({ children }) => <p className="leading-relaxed text-onyx-secondary">{children}</p>,
          ul: ({ children }) => <ul className="list-disc space-y-1 pl-5">{children}</ul>,
          ol: ({ children }) => <ol className="list-decimal space-y-1 pl-5">{children}</ol>,
          li: ({ children }) => <li className="text-onyx-secondary">{children}</li>,
          strong: ({ children }) => <strong className="font-semibold text-onyx-ink">{children}</strong>,
          a: ({ href, children }) => (
            <a
              href={href}
              target="_blank"
              rel="noreferrer"
              className="font-medium text-onyx-accent underline decoration-onyx-accent/40 underline-offset-2 hover:decoration-onyx-accent"
            >
              {children}
            </a>
          ),
          blockquote: ({ children }) => (
            <blockquote className="rounded-r-lg border-l-2 border-onyx-accent bg-onyx-surface px-3 py-2 text-xs text-onyx-secondary">
              {children}
            </blockquote>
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
          img: ({ src, alt }) => (
            <img
              src={src}
              alt={alt ?? ""}
              loading="lazy"
              className="my-2 max-h-80 max-w-full rounded-xl border border-onyx-border object-contain"
            />
          ),
          table: ({ children }) => (
            <div className="overflow-x-auto rounded-lg border border-onyx-border">
              <table className="w-full border-collapse text-left text-xs">{children}</table>
            </div>
          ),
          th: ({ children }) => (
            <th className="border-b border-onyx-border bg-onyx-surface px-3 py-2 font-semibold text-onyx-ink">
              {children}
            </th>
          ),
          td: ({ children }) => (
            <td className="border-b border-onyx-border/60 px-3 py-2 text-onyx-secondary">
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
