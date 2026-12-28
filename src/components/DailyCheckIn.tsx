import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { Button } from "./ui/button-clean";
import { Input } from "./ui/input";
import { Switch } from "./ui/switch-clean";

type Settings = { enabled: boolean; local_time: string };

export function DailyCheckIn({ bot }: { bot: string }) {
  const [saved, setSaved] = useState<Settings>();
  const [time, setTime] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    void invoke<Settings>("get_check_in", { bot }).then((settings) => {
      if (active) {
        setSaved(settings);
        setTime(settings.local_time);
      }
    }).catch((err) => {
      if (active) setError(formatBackendError(err));
    });
    return () => { active = false; };
  }, [bot]);

  async function save(enabled: boolean, localTime: string) {
    setSaving(true);
    setError("");
    try {
      const settings = await invoke<Settings>("save_check_in", {
        bot, settings: { enabled, local_time: localTime },
      });
      setSaved(settings);
      setTime(settings.local_time);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setSaving(false);
    }
  }

  if (!isTauriRuntime()) return null;
  return (
    <section className="routine-item" aria-label="Daily check-in">
      <Switch
        placement="end"
        size="sm"
        label="Daily check-in"
        description="Send an Inbox brief while WiskBot is open or in the tray."
        checked={saved?.enabled ?? false}
        disabled={!saved || saving || (!saved.enabled && !time)}
        onChange={() => { if (saved) void save(!saved.enabled, saved.enabled ? saved.local_time : time); }}
      />
      {saved && (
        <div className="routine-item__footer">
          <label className="field">
            <span className="field__label">Local time</span>
            <Input
              type="time"
              value={time}
              disabled={saving}
              onChange={(event) => setTime(event.target.value)}
              onKeyDown={(event) => { if (event.key === "Enter") event.preventDefault(); }}
            />
          </label>
          {saved.enabled && (
            <Button type="button" size="sm" variant="secondary"
              disabled={saving || !time || time === saved.local_time}
              onClick={() => void save(true, time)}>
              {saving ? "Saving…" : "Save time"}
            </Button>
          )}
        </div>
      )}
      {error && <p className="field__hint break-words" role="alert">{error}</p>}
    </section>
  );
}
