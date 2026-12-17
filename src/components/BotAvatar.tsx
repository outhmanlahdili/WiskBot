import { getAvatarOption } from "../assets/avatars";

interface BotAvatarProps {
  avatarId?: string;
  name: string;
  size?: "xs" | "sm" | "md" | "lg" | "xl";
  decorative?: boolean;
}

export function BotAvatar({
  avatarId,
  name,
  size = "md",
  decorative = false,
}: BotAvatarProps) {
  const option = getAvatarOption(avatarId);
  const initial = (name.trim().charAt(0) || "W").toUpperCase();

  return (
    <span
      className={`bot-avatar bot-avatar--${size}`}
      aria-hidden={decorative ? "true" : undefined}
      aria-label={decorative ? undefined : `${name} avatar`}
    >
      {option ? (
        <img src={option.src} alt={decorative ? "" : name} draggable={false} />
      ) : (
        <span aria-hidden="true">{initial}</span>
      )}
    </span>
  );
}
