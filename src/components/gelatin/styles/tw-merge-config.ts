import type { TWMCustomConfig } from "tailwind-variants/config";

export const TW_MERGE = {
  twMerge: true,
  twMergeConfig: {
    extend: {
      theme: {
        text: ["caption", "body"],
      },
    },
  },
} satisfies TWMCustomConfig;
