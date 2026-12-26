import { useEffect, useState } from "react";
import {
  formatBackendError, getDesktopSettings, isTauriRuntime, setDesktopSetting,
  type DesktopSetting, type DesktopSettings,
} from "@/api/bots";
import { SolidBell, SolidTray, SolidWindows } from "./icons";
import { Switch } from "@/components/ui/switch";

const options = [
  ["close_to_tray", SolidTray, "Close to system tray", "Keep local routines running when you close the window. Quit from the tray menu."],
  ["startup", SolidWindows, "Launch at Windows startup", "Start WiskBot in the tray when you sign in."],
  ["notifications", SolidBell, "Desktop notifications", "Get Windows alerts when local tasks finish, fail, or need approval."],
] as const;

export function DesktopSettingsGroup() {
  const [settings, setSettings] = useState<DesktopSettings | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    getDesktopSettings().then(
      (value) => { if (active) setSettings(value); },
      (err) => { if (active) setError(formatBackendError(err)); },
    );
    return () => { active = false; };
  }, []);

  async function update(key: DesktopSetting, enabled: boolean) {
    setSaving(true);
    setError("");
    try {
      setSettings(await setDesktopSetting(key, enabled));
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setSaving(false);
    }
  }

  if (!isTauriRuntime()) return null;
  return (
    <div className="settings-group">
      <h4 className="settings-group__heading">Background activity</h4>
      <div className="settings-card">
        {options.map(([key, Icon, label, hint]) => {
          const problem = key === "startup" ? settings?.startup_error
            : settings && !settings.tray_ready ? "The Windows tray is unavailable. Keep the window open for local routines." : null;
          return (
            <div className="settings-row" key={key}>
              <div className="settings-row__main">
                <span className="settings-row__leading" aria-hidden="true"><Icon size={17} /></span>
                <div className="settings-row__info">
                  <label className="settings-row__label" htmlFor={key}>{label}</label>
                  <span className="settings-row__hint" id={key + "-hint"}>{problem || hint}</span>
                </div>
              </div>
              <Switch
                id={key}
                aria-describedby={key + "-hint"}
                checked={!!settings?.[key] && !problem}
                disabled={!settings || saving || !!problem}
                onCheckedChange={(enabled) => void update(key, enabled)}
              />
            </div>
          );
        })}
      </div>
      {error && <p role="alert" className="settings-row__hint">{error}</p>}
    </div>
  );
}
