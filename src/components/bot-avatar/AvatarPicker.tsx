import { useRef, type CSSProperties, type KeyboardEvent } from "react";
import { BotAvatar } from "../BotAvatar";
import {
  BOT_COLORS,
  BOT_SHAPES,
  encodeAvatarId,
  resolveAvatar,
  type BotColorId,
  type BotShapeId,
} from "./shapes";

interface AvatarPickerProps {
  value: string;
  onChange: (nextAvatarId: string) => void;
  /** Compact mode fits tighter inspector panels */
  compact?: boolean;
}

export function AvatarPicker({ value, onChange, compact = false }: AvatarPickerProps) {
  const { shapeId, colorId } = resolveAvatar(value);
  const shapeRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const colorRefs = useRef<Array<HTMLButtonElement | null>>([]);

  function selectShape(nextShape: BotShapeId) {
    onChange(encodeAvatarId(nextShape, colorId));
  }

  function selectColor(nextColor: BotColorId) {
    onChange(encodeAvatarId(shapeId, nextColor));
  }

  function handleShapeKeyDown(e: KeyboardEvent<HTMLButtonElement>, index: number) {
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      nextIdx = (index + 1) % BOT_SHAPES.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      nextIdx = (index - 1 + BOT_SHAPES.length) % BOT_SHAPES.length;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      selectShape(BOT_SHAPES[nextIdx].id);
      shapeRefs.current[nextIdx]?.focus();
    }
  }

  function handleColorKeyDown(e: KeyboardEvent<HTMLButtonElement>, index: number) {
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      nextIdx = (index + 1) % BOT_COLORS.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      nextIdx = (index - 1 + BOT_COLORS.length) % BOT_COLORS.length;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      selectColor(BOT_COLORS[nextIdx].id);
      colorRefs.current[nextIdx]?.focus();
    }
  }

  return (
    <div className={`avatar-customizer ${compact ? "avatar-customizer--compact" : ""}`}>
      <div className="avatar-customizer__group">
        <span className="field__label">Shape</span>
        <div
          className="avatar-shape-grid"
          role="radiogroup"
          aria-label="Choose mascot shape"
        >
          {BOT_SHAPES.map((shape, idx) => {
            const selected = shape.id === shapeId;
            return (
              <button
                key={shape.id}
                ref={(el) => {
                  shapeRefs.current[idx] = el;
                }}
                type="button"
                role="radio"
                aria-checked={selected}
                aria-label={shape.label}
                tabIndex={selected ? 0 : -1}
                title={shape.label}
                className={`avatar-option ${selected ? "avatar-option--selected" : ""}`}
                onClick={() => selectShape(shape.id)}
                onKeyDown={(e) => handleShapeKeyDown(e, idx)}
              >
                <BotAvatar
                  avatarId={encodeAvatarId(shape.id, colorId)}
                  name={shape.label}
                  size="sm"
                  animated={false}
                  decorative
                />
              </button>
            );
          })}
        </div>
      </div>

      <div className="avatar-customizer__group">
        <span className="field__label">Color</span>
        <div
          className="avatar-color-row"
          role="radiogroup"
          aria-label="Choose mascot color"
        >
          {BOT_COLORS.map((color, idx) => {
            const selected = color.id === colorId;
            return (
              <button
                key={color.id}
                ref={(el) => {
                  colorRefs.current[idx] = el;
                }}
                type="button"
                role="radio"
                aria-checked={selected}
                aria-label={color.label}
                tabIndex={selected ? 0 : -1}
                title={color.label}
                className={`color-swatch ${selected ? "color-swatch--selected" : ""}`}
                style={
                  {
                    "--swatch-fill": color.fill,
                    "--swatch-fill-dark": color.fillDark,
                  } as CSSProperties
                }
                onClick={() => selectColor(color.id)}
                onKeyDown={(e) => handleColorKeyDown(e, idx)}
              />
            );
          })}
        </div>
      </div>
    </div>
  );
}
