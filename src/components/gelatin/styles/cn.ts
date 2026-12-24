import { type CnOptions, cnMerge } from "tailwind-variants/config";

import { TW_MERGE } from "./tw-merge-config";

export function cn(...classes: CnOptions): string {
  return cnMerge(...classes)(TW_MERGE);
}
