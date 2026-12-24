import type { CSSProperties, ReactNode } from "react";

/**
 * Minimal, single-color provider marks drawn in a 24×24 grid.
 * Simplified geometric glyphs (not official artwork) so they stay crisp at 14–20px
 * and sit quietly inside WiskBot's hairline UI.
 */

type Mark = {
  /** Glyph tint. `currentColor` follows the surrounding text color. */
  color: string;
  glyph: ReactNode;
};

const MARKS: Record<string, Mark> = {
  ollama: {
    color: "currentColor",
    glyph: (
      <g fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinecap="round" strokeLinejoin="round">
        <path d="M8 9.5V5.2c0-.9 1.2-1.2 1.6-.4L10.8 7" />
        <path d="M16 9.5V5.2c0-.9-1.2-1.2-1.6-.4L13.2 7" />
        <path d="M6.5 20v-5.5C6.5 10.9 8.9 8 12 8s5.5 2.9 5.5 6.5V20" />
        <circle cx="9.8" cy="13.2" r="0.6" fill="currentColor" />
        <circle cx="14.2" cy="13.2" r="0.6" fill="currentColor" />
        <path d="M10.8 16.2c.7.5 1.7.5 2.4 0" />
      </g>
    ),
  },
  lmstudio: {
    color: "#6d5dfc",
    glyph: (
      <g fill="currentColor">
        <rect x="4" y="5" width="11" height="2.6" rx="1.3" />
        <rect x="7" y="9.2" width="13" height="2.6" rx="1.3" />
        <rect x="4" y="13.4" width="12" height="2.6" rx="1.3" />
        <rect x="8" y="17.6" width="9" height="2.6" rx="1.3" />
      </g>
    ),
  },
  openrouter: {
    color: "currentColor",
    glyph: (
      <g fill="none" stroke="currentColor" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round">
        <path d="M3.5 12h3.2c2.2 0 3-1.2 4.2-3.2S13.3 5.5 15.6 5.5H20" />
        <path d="M6.7 12c2.2 0 3 1.2 4.2 3.2s2.4 3.3 4.7 3.3H20" />
        <path d="M17.5 3l2.7 2.5-2.7 2.5" />
        <path d="M17.5 16l2.7 2.5-2.7 2.5" />
      </g>
    ),
  },
  groq: {
    color: "#f55036",
    glyph: (
      <g fill="none" stroke="currentColor" strokeWidth={1.9} strokeLinecap="round">
        <circle cx="12" cy="10.5" r="5" />
        <path d="M17 10.5v3.8a5 5 0 0 1-8.6 3.5" />
      </g>
    ),
  },
  google_ai_studio: {
    color: "#3b82f6",
    glyph: (
      <path
        fill="currentColor"
        d="M12 2.5c.5 4.9 4.6 9 9.5 9.5-4.9.5-9 4.6-9.5 9.5-.5-4.9-4.6-9-9.5-9.5 4.9-.5 9-4.6 9.5-9.5Z"
      />
    ),
  },
  openai: {
    color: "currentColor",
    glyph: (
      <g fill="none" stroke="currentColor" strokeWidth={1.5}>
        {[0, 60, 120, 180, 240, 300].map((deg) => (
          <rect key={deg} x="9.6" y="3.4" width="4.8" height="10" rx="2.4" transform={`rotate(${deg} 12 12)`} />
        ))}
      </g>
    ),
  },
  anthropic: {
    color: "#d97757",
    glyph: (
      <g fill="currentColor">
        <path d="M13.9 4.5h3.2L22 19.5h-3.2l-4.9-15Z" />
        <path d="M7 4.5h3.3l4.9 15h-3.3l-1-3.2H5.8l-1 3.2H1.5L7 4.5Zm-.2 9h3.1L8.4 8.8l-1.6 4.7Z" />
      </g>
    ),
  },
  deepseek: {
    color: "#4d6bfe",
    glyph: (
      <g fill="none" stroke="currentColor" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round">
        <path d="M3.5 12.5c1.5 4 5 6.5 9 6.5 4.6 0 8-3.4 8-7.5 0-2-1-3.5-2.5-3.5-1.6 0-2.4 1.6-2.4 3.2 0 2.4-2 4.3-4.6 4.3-3 0-5-2.2-5.5-5" />
        <path d="M20.5 6.5c-.6-1.4-2-2.5-3.5-2.5" />
        <circle cx="14.8" cy="10.2" r="0.6" fill="currentColor" stroke="none" />
      </g>
    ),
  },
  mistral: {
    color: "#fa520f",
    glyph: (
      <g fill="currentColor">
        <rect x="3" y="4" width="4" height="4" />
        <rect x="17" y="4" width="4" height="4" />
        <rect x="3" y="8" width="8" height="4" />
        <rect x="13" y="8" width="8" height="4" />
        <rect x="3" y="12" width="18" height="4" />
        <rect x="3" y="16" width="4" height="4" />
        <rect x="10" y="16" width="4" height="4" />
        <rect x="17" y="16" width="4" height="4" />
      </g>
    ),
  },
  xai: {
    color: "currentColor",
    glyph: (
      <g fill="none" stroke="currentColor" strokeWidth={1.9} strokeLinecap="round">
        <path d="M4.5 4.5l9.5 15" />
        <path d="M4.5 19.5l5.6-6.2" />
        <path d="M19.5 3.5v16" />
        <path d="M13.2 10.3l5.6-6.2" />
      </g>
    ),
  },
  together: {
    color: "#0f6fff",
    glyph: (
      <g fill="none" stroke="currentColor" strokeWidth={1.6}>
        <circle cx="8.8" cy="8.8" r="4.3" />
        <circle cx="15.2" cy="8.8" r="4.3" />
        <circle cx="8.8" cy="15.2" r="4.3" />
        <circle cx="15.2" cy="15.2" r="4.3" />
      </g>
    ),
  },
};

const CUSTOM_MARK: Mark = {
  color: "currentColor",
  glyph: (
    <g fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinecap="round" strokeLinejoin="round">
      <path d="M9 4.5v4" />
      <path d="M15 4.5v4" />
      <path d="M6.5 8.5h11v2.5a5.5 5.5 0 0 1-11 0V8.5Z" />
      <path d="M12 16.5v3" />
    </g>
  ),
};

export interface ProviderLogoProps {
  provider: string;
  /** Pixel size of the glyph box. */
  size?: number;
  /** Render inside a subtle hairline tile (Settings rows). */
  tile?: boolean;
  className?: string;
  title?: string;
}

export function ProviderLogo({ provider, size = 16, tile = false, className, title }: ProviderLogoProps) {
  const mark = MARKS[provider] ?? CUSTOM_MARK;
  const style: CSSProperties = { color: mark.color };

  const svg = (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      role={title ? "img" : undefined}
      aria-hidden={title ? undefined : true}
      aria-label={title}
      style={tile ? undefined : style}
      className={tile ? undefined : ["provider-logo", className].filter(Boolean).join(" ")}
      focusable="false"
    >
      {mark.glyph}
    </svg>
  );

  if (!tile) return svg;

  return (
    <span
      className={["provider-logo-tile", className].filter(Boolean).join(" ")}
      style={{ ...style, width: size + 14, height: size + 14 }}
      title={title}
    >
      {svg}
    </span>
  );
}

export default ProviderLogo;
