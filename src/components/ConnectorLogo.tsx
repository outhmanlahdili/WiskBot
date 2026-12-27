export type ConnectorId = "github" | "notion" | "calendar" | "gmail";

interface ConnectorLogoProps {
  service: ConnectorId;
  size?: number;
  className?: string;
}

/**
 * Recognizable brand marks for WiskBot's native connectors.
 * Monochrome marks (GitHub, Notion) use `currentColor` for crisp Light & Dark parity.
 * Google Workspace marks (Calendar, Gmail) preserve official brand colors.
 */
export function ConnectorLogo({ service, size = 18, className }: ConnectorLogoProps) {
  switch (service) {
    case "github":
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 24 24"
          fill="currentColor"
          className={className}
          aria-hidden="true"
        >
          <path d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12" />
        </svg>
      );
    case "notion":
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 24 24"
          fill="currentColor"
          className={className}
          aria-hidden="true"
        >
          <path d="M4.459 4.208c.746.606 1.026.56 2.428.466l13.215-.793c.28 0 .047-.28-.046-.326L17.86 1.968c-.42-.326-.98-.7-2.055-.607L3.01 2.295c-.466.046-.56.28-.374.466zm.793 3.08v13.904c0 .747.373 1.027 1.214.98l14.523-.84c.841-.046.935-.56.935-1.167V6.354c0-.606-.233-.933-.748-.886l-15.177.887c-.56.047-.747.327-.747.933zm14.337.745c.093.42 0 .84-.42.888l-.7.14v10.264c-.608.327-1.168.514-1.635.514-.748 0-.935-.234-1.495-.933l-4.577-7.186v6.952L12.21 19s0 .84-1.168.84l-3.222.186c-.093-.186 0-.653.327-.746l.84-.233V9.854L7.822 9.76c-.094-.42.14-1.026.793-1.073l3.456-.233 4.764 7.279v-6.44l-1.215-.14c-.093-.514.28-.886.747-.933zM1.936 1.035l13.31-.98c1.634-.14 2.055-.047 3.082.7l4.249 2.986c.7.513.934.653.934 1.213v16.378c0 1.026-.373 1.634-1.68 1.726l-15.458.934c-.98.047-1.448-.093-1.962-.747l-3.129-4.06c-.56-.747-.793-1.306-.793-1.96V2.667c0-.839.374-1.54 1.447-1.632z" />
        </svg>
      );
    case "calendar":
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 24 24"
          className={className}
          aria-hidden="true"
        >
          <path fill="#fff" d="M6.5 6.5h11v11h-11z" />
          <path
            fill="#1967D2"
            d="M17.5 22l4.5-4.5h-4.5V22z"
          />
          <path
            fill="#4285F4"
            d="M17.5 6.5V2H4.25A2.25 2.25 0 002 4.25V17.5h4.5V6.5h11z"
          />
          <path
            fill="#EA4335"
            d="M17.5 22v-4.5H6.5V22h11z"
          />
          <path
            fill="#188038"
            d="M2 17.5v2.25A2.25 2.25 0 004.25 22H6.5v-4.5H2z"
          />
          <path
            fill="#34A853"
            d="M22 6.5h-4.5v11H22v-11z"
          />
          <path
            fill="#FBBC04"
            d="M22 6.5V4.25A2.25 2.25 0 0019.75 2H17.5v4.5H22z"
          />
          <text
            x="12"
            y="15.2"
            textAnchor="middle"
            fontFamily="Inter, sans-serif"
            fontSize="8.5"
            fontWeight="700"
            fill="#1967D2"
          >
            31
          </text>
        </svg>
      );
    case "gmail":
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 24 24"
          className={className}
          aria-hidden="true"
        >
          <path
            fill="#4285F4"
            d="M2.5 19.5h3.5V11L1 7.25V18a1.5 1.5 0 001.5 1.5z"
          />
          <path
            fill="#34A853"
            d="M18 19.5h3.5A1.5 1.5 0 0023 18V7.25L18 11v8.5z"
          />
          <path
            fill="#FBBC04"
            d="M18 6v5l5-3.75V5.5a2 2 0 00-3.2-1.6L18 6z"
          />
          <path
            fill="#EA4335"
            d="M6 11V6l6 4.5L18 6v5l-6 4.5L6 11z"
          />
          <path
            fill="#C5221F"
            d="M1 5.5v1.75L6 11V6L4.2 3.9A2 2 0 001 5.5z"
          />
        </svg>
      );
  }
}
