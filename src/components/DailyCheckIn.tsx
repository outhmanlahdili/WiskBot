import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { ChevronRight, Clock, RotateCcw } from "./icons";
import { Button } from "./ui/button-clean";
import { Input } from "./ui/input";
import { Switch } from "./ui/switch-clean";

type Settings = { enabled: boolean; local_time: string; initiative?: boolean };

export function DailyCheckIn({ bot }: { bot: string }) {
  const [saved, setSaved] = useState<Settings>();
  const [time, setTime] = useState("");
  const [saving, setSaving] = useState(false);
  const [checking, setChecking] = useState(false);
  const [statusMsg, setStatusMsg] = useState("");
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

  async function save(enabled: boolean, localTime: string, initiative: boolean) {
    setSaving(true);
    setStatusMsg("");
    setError("");
    try {
      const settings = await invoke<Settings>("save_check_in", {
        bot, settings: { enabled, local_time: localTime, initiative: enabled && initiative },
      });
      setSaved(settings);
      setTime(settings.local_time);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setSaving(false);
    }
  }

  async function checkNow() {
    setChecking(true);
    setStatusMsg("");
    setError("");
    try {
      const msg = await invoke<string>("check_in_now", { bot });
      setStatusMsg(msg);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setChecking(false);
    }
  }

  if (!isTauriRuntime()) return null;
  const initiativeEnabled = Boolean(saved?.initiative);
  const summaryStatus = error
    ? "Needs attention"
    : !saved
      ? "Loading…"
      : saved.enabled
        ? initiativeEnabled
          ? "On · Initiative"
          : "On"
        : "Off";
  return (
    <details className="routine-disclosure">
      <summary>
        <Clock size={18} aria-hidden="true" />
        <span>Daily check-in</span>
        <small>{summaryStatus}</small>
        <ChevronRight size={15} aria-hidden="true" />
      </summary>
      <section className="routine-item" aria-label="Daily check-in">
        <Switch
          placement="end"
          size="sm"
          label="Schedule check-in"
          description="Send an Inbox brief while WiskBot is open or in the tray."
          checked={saved?.enabled ?? false}
          disabled={!saved || saving || (!saved.enabled && !time)}
          onChange={() => {
            if (saved) void save(!saved.enabled, saved.enabled ? saved.local_time : time, false);
          }}
        />
        {saved?.enabled && (
          <Switch
            placement="end"
            size="sm"
            label="Teammate initiative"
            description="Adds a daily brief and checks every 2h while WiskBot is open. Approved proposals are saved locally only; sends and actions require separate approval."
            checked={initiativeEnabled}
            disabled={saving}
            onChange={() => void save(true, saved.local_time, !initiativeEnabled)}
          />
        )}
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
              <div className="flex flex-wrap items-center gap-2">
                <Button type="button" size="sm" variant="secondary"
                  disabled={saving || checking || !time || time === saved.local_time}
                  onClick={() => void save(true, time, initiativeEnabled)}>
                  {saving ? "Saving…" : "Save time"}
                </Button>
                <Button type="button" size="sm" variant="secondary"
                  disabled={saving || checking}
                  loading={checking}
                  icon={<RotateCcw size={13} aria-hidden="true" />}
                  onClick={() => void checkNow()}>
                  {checking ? "Checking…" : "Check now"}
                </Button>
              </div>
            )}
          </div>
        )}
        {statusMsg && !error && <p className="field__hint" role="status">{statusMsg}</p>}
        {error && <p className="field__hint break-words" role="alert">{error}</p>}
      </section>
    </details>
  );
}
