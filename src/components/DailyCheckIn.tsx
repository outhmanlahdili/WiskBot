import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatBackendError, getProactiveSources, isTauriRuntime } from "../api/bots";
import type { ProactiveCheckInSettings, WatchedSource } from "../types/bot";
import { isValidHHMM, sourceStatusLabel } from "../lib/proactiveHelpers";
import { ChevronRight, Clock, RotateCcw } from "./icons";
import { Button } from "./ui/button-clean";
import { Input } from "./ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "./ui/select";
import { Switch } from "./ui/switch-clean";

const NUDGE_CAPS = [1, 2, 3, 5, 10];

export function DailyCheckIn({ bot }: { bot: string }) {
  const [saved, setSaved] = useState<ProactiveCheckInSettings>();
  const [time, setTime] = useState("");
  const [quietStart, setQuietStart] = useState("22:00");
  const [quietEnd, setQuietEnd] = useState("08:00");
  const [sources, setSources] = useState<WatchedSource[]>([]);
  const [saving, setSaving] = useState(false);
  const [checking, setChecking] = useState(false);
  const [statusMsg, setStatusMsg] = useState("");
  const [error, setError] = useState("");

  const loadSources = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const list = await getProactiveSources(bot);
      setSources(list);
    } catch {
      // Keep UI usable even if source introspection fails temporarily.
    }
  }, [bot]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    void invoke<ProactiveCheckInSettings>("get_check_in", { bot })
      .then((settings) => {
        if (active) {
          setSaved(settings);
          setTime(settings.local_time);
          setQuietStart(settings.quiet_start ?? "22:00");
          setQuietEnd(settings.quiet_end ?? "08:00");
        }
      })
      .catch((err) => {
        if (active) setError(formatBackendError(err));
      });
    void loadSources();
    return () => {
      active = false;
    };
  }, [bot, loadSources]);

  async function save(patch: Partial<ProactiveCheckInSettings>) {
    if (!saved) return;
    const next: ProactiveCheckInSettings = {
      enabled: patch.enabled ?? saved.enabled,
      local_time: patch.local_time ?? saved.local_time,
      initiative: patch.initiative ?? Boolean(saved.initiative),
      initiative_paused: patch.initiative_paused ?? Boolean(saved.initiative_paused),
      quiet_hours_enabled: patch.quiet_hours_enabled ?? Boolean(saved.quiet_hours_enabled),
      quiet_start: patch.quiet_start ?? (saved.quiet_start || "22:00"),
      quiet_end: patch.quiet_end ?? (saved.quiet_end || "08:00"),
      max_nudges_per_day: patch.max_nudges_per_day ?? (saved.max_nudges_per_day || 3),
    };
    if (!next.enabled) {
      next.initiative = false;
      next.initiative_paused = false;
    }
    if (!isValidHHMM(next.quiet_start || "") || !isValidHHMM(next.quiet_end || "")) {
      setError("Quiet hours must be in HH:MM format.");
      return;
    }
    setSaving(true);
    setStatusMsg("");
    setError("");
    try {
      const updated = await invoke<ProactiveCheckInSettings>("save_check_in", {
        bot,
        settings: next,
      });
      setSaved(updated);
      setTime(updated.local_time);
      setQuietStart(updated.quiet_start ?? "22:00");
      setQuietEnd(updated.quiet_end ?? "08:00");
      void loadSources();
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
      void loadSources();
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setChecking(false);
    }
  }

  if (!isTauriRuntime()) return null;
  const initiativeEnabled = Boolean(saved?.initiative);
  const initiativePaused = Boolean(saved?.initiative_paused);
  const quietEnabled = Boolean(saved?.quiet_hours_enabled);
  const maxNudges = saved?.max_nudges_per_day ?? 3;
  const quietDirty =
    saved &&
    (quietStart !== (saved.quiet_start ?? "22:00") ||
      quietEnd !== (saved.quiet_end ?? "08:00"));

  const summaryStatus = error
    ? "Needs attention"
    : !saved
      ? "Loading…"
      : saved.enabled
        ? initiativeEnabled
          ? initiativePaused
            ? "Paused"
            : "On · Initiative"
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
            if (saved) {
              void save({
                enabled: !saved.enabled,
                local_time: saved.enabled ? saved.local_time : time,
                initiative: false,
                initiative_paused: false,
              });
            }
          }}
        />
        {saved?.enabled && (
          <Switch
            placement="end"
            size="sm"
            label="Teammate initiative"
            description="Resurfaces unfinished commitments and diagnoses failed routines every 2h. Any file write or send waits for your approval."
            checked={initiativeEnabled}
            disabled={saving}
            onChange={() =>
              void save({
                initiative: !initiativeEnabled,
                initiative_paused: false,
              })
            }
          />
        )}
        {saved?.enabled && initiativeEnabled && (
          <>
            <Switch
              placement="end"
              size="sm"
              label="Pause initiative"
              description="Silences inferred follow-ups and checks temporarily. Explicit reminders still deliver."
              checked={initiativePaused}
              disabled={saving}
              onChange={() => void save({ initiative_paused: !initiativePaused })}
            />
            <Switch
              placement="end"
              size="sm"
              label="Quiet hours"
              description="Suppress non-urgent proactive nudges during these local hours."
              checked={quietEnabled}
              disabled={saving}
              onChange={() => void save({ quiet_hours_enabled: !quietEnabled })}
            />
            {quietEnabled && (
              <div className="flex flex-wrap items-end gap-2">
                <label className="field flex-1 min-w-[96px]">
                  <span className="field__label">Quiet start</span>
                  <Input
                    type="time"
                    value={quietStart}
                    disabled={saving}
                    onChange={(e) => setQuietStart(e.target.value)}
                  />
                </label>
                <label className="field flex-1 min-w-[96px]">
                  <span className="field__label">Quiet end</span>
                  <Input
                    type="time"
                    value={quietEnd}
                    disabled={saving}
                    onChange={(e) => setQuietEnd(e.target.value)}
                  />
                </label>
                {quietDirty && (
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    disabled={saving}
                    onClick={() =>
                      void save({ quiet_start: quietStart, quiet_end: quietEnd })
                    }
                  >
                    Save
                  </Button>
                )}
              </div>
            )}
            <div className="field">
              <span className="field__label" id="daily-checkin-max-nudges">
                Max nudges per day
              </span>
              <Select
                value={String(maxNudges)}
                disabled={saving}
                onValueChange={(v) => void save({ max_nudges_per_day: Number(v) })}
              >
                <SelectTrigger
                  aria-labelledby="daily-checkin-max-nudges"
                  size="sm"
                  className="w-full"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {NUDGE_CAPS.map((n) => (
                    <SelectItem key={n} value={String(n)}>
                      {n} nudge{n === 1 ? "" : "s"} / day
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </>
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
                onKeyDown={(event) => {
                  if (event.key === "Enter") event.preventDefault();
                }}
              />
            </label>
            {saved.enabled && (
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={saving || checking || !time || time === saved.local_time}
                  onClick={() => void save({ local_time: time })}
                >
                  {saving ? "Saving…" : "Save time"}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={saving || checking}
                  loading={checking}
                  icon={<RotateCcw size={13} aria-hidden="true" />}
                  onClick={() => void checkNow()}
                >
                  {checking ? "Checking…" : "Check now"}
                </Button>
              </div>
            )}
          </div>
        )}
        {sources.length > 0 && (
          <div
            className="mt-2 pt-2 space-y-1.5"
            style={{ borderTop: "1px solid var(--border-subtle)" }}
          >
            <div
              className="text-[11.5px] font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              Watched sources
            </div>
            <ul className="space-y-1">
              {sources.map((src) => (
                <li
                  key={src.id}
                  className="flex items-center justify-between gap-2 text-[11.5px]"
                  title={src.detail}
                >
                  <span
                    className="truncate"
                    style={{ color: "var(--text-primary)" }}
                  >
                    {src.label}
                  </span>
                  <span
                    className="shrink-0 rounded-full px-2 py-0.5 text-[10.5px] font-medium"
                    style={{
                      background:
                        src.status === "active"
                          ? "var(--brand-emerald-soft)"
                          : src.status === "privacy_blocked"
                            ? "var(--warning-bg)"
                            : "var(--bg-surface-hover)",
                      color:
                        src.status === "active"
                          ? "var(--brand-emerald-ink)"
                          : src.status === "privacy_blocked"
                            ? "var(--warning-text)"
                            : "var(--text-muted)",
                    }}
                  >
                    {sourceStatusLabel(src.status)}
                  </span>
                </li>
              ))}
            </ul>
          </div>
        )}
        <p className="field__hint">
          Runs via the local desktop scheduler while WiskBot is open or in the system tray. When your PC is asleep or off, reminders and check-ins catch up once after wake or next launch.
        </p>
        {statusMsg && !error && (
          <p className="field__hint" role="status">
            {statusMsg}
          </p>
        )}
        {error && (
          <p className="field__hint break-words" role="alert">
            {error}
          </p>
        )}
      </section>
    </details>
  );
}
