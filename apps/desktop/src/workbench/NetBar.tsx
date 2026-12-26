import { Play, Stop } from "@phosphor-icons/react";
import { type ReactNode, useEffect, useRef } from "react";
import { t } from "@/lib/i18n";
import { Button } from "@/ui";

/** Top line of network tools: what to ask, and the button that sends it. Nothing goes out before that. */
export function NetBar({
  children,
  run,
  running,
  cancel,
  disabled,
  label,
}: {
  children?: ReactNode;
  run: () => void;
  running: boolean;
  cancel: () => void;
  disabled?: boolean;
  label: string;
}) {
  const latest = useRef(run);
  latest.current = run;
  useEffect(() => {
    const go = () => latest.current();
    addEventListener("xnz:run", go);
    return () => removeEventListener("xnz:run", go);
  }, []);
  return (
    <form
      className="net-bar"
      onSubmit={(e) => {
        e.preventDefault();
        if (!disabled && !running) run();
      }}
    >
      {children}
      {running ? (
        <Button icon={<Stop size={14} weight="fill" />} onClick={cancel}>
          {t("ui.cancel")}
        </Button>
      ) : (
        <Button type="submit" variant="primary" disabled={disabled} icon={<Play size={14} weight="fill" />}>
          {label}
        </Button>
      )}
    </form>
  );
}
