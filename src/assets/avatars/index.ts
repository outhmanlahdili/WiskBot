import wiskBrand from "./wisk-brand.jpg";
import codeSvg from "./code.svg";
import researchSvg from "./research.svg";
import terminalSvg from "./terminal.svg";
import leafSvg from "./leaf.svg";
import compassSvg from "./compass.svg";
import sparkSvg from "./spark.svg";

export interface AvatarOption {
  id: string;
  label: string;
  src: string;
}

export const AVATAR_OPTIONS: AvatarOption[] = [
  { id: "wisk", label: "Wisk", src: wiskBrand },
  { id: "code", label: "Code", src: codeSvg },
  { id: "research", label: "Research", src: researchSvg },
  { id: "terminal", label: "Terminal", src: terminalSvg },
  { id: "leaf", label: "Leaf", src: leafSvg },
  { id: "compass", label: "Compass", src: compassSvg },
  { id: "spark", label: "Spark", src: sparkSvg },
];

export function getAvatarOption(avatarId: string | undefined): AvatarOption | undefined {
  if (!avatarId) return undefined;
  return AVATAR_OPTIONS.find((item) => item.id === avatarId);
}
