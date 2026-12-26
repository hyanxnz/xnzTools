import { CaretDown, Check, Copy, WarningCircle } from "@phosphor-icons/react";
import {
  type ButtonHTMLAttributes,
  type ReactNode,
  type RefObject,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";

type BtnProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "default" | "primary" | "ghost" | "danger";
  small?: boolean;
  icon?: ReactNode;
};

export function Button({ variant = "default", small, icon, className = "", children, ...rest }: BtnProps) {
  return (
    <button type="button" className={`btn ${variant} ${small ? "small" : ""} ${className}`} {...rest}>
      {icon}
      {children}
    </button>
  );
}

/** Icon-only button. `label` is both the accessible name and the tooltip. */
export function IconButton({
  label,
  shortcut,
  icon,
  small,
  variant = "ghost",
  className = "",
  ...rest
}: BtnProps & { label: string; shortcut?: string }) {
  return (
    <button
      type="button"
      className={`btn icon ${variant} ${small ? "small" : ""} ${className}`}
      aria-label={label}
      data-tip={shortcut ? `${label} (${shortcut})` : label}
      {...rest}
    >
      {icon}
    </button>
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: { value: T; label: ReactNode }[];
  onChange: (v: T) => void;
  label: string;
}) {
  const move = (e: React.KeyboardEvent) => {
    const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!d) return;
    e.preventDefault();
    const i = options.findIndex((o) => o.value === value);
    const next = (i + d + options.length) % options.length;
    onChange(options[next]!.value);
    (e.currentTarget.children[next] as HTMLElement).focus();
  };
  return (
    <div className="segmented" role="radiogroup" aria-label={label} onKeyDown={move}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          tabIndex={o.value === value ? 0 : -1}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Select<T extends string>({
  value,
  options,
  onChange,
  label,
  id,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  label?: string;
  id?: string;
}) {
  return (
    <select id={id} className="select" value={value} aria-label={label} onChange={(e) => onChange(e.target.value as T)}>
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  labelledBy,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label?: string;
  labelledBy?: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      className="switch"
      aria-checked={checked}
      aria-label={label}
      aria-labelledby={labelledBy}
      onClick={() => onChange(!checked)}
    />
  );
}

/** Label + control. `inline` puts them on one line, for switches and short selects. */
export function Field({
  label,
  hint,
  error,
  inline,
  children,
}: {
  label: string;
  hint?: string;
  error?: string;
  inline?: boolean;
  children: (ids: { id: string; describedBy?: string }) => ReactNode;
}) {
  const id = useId();
  const describedBy = hint || error ? `${id}-d` : undefined;
  return (
    <div className="stack" style={{ gap: 5 }}>
      <div className={`field ${inline ? "inline" : ""}`}>
        <label className="field-label" htmlFor={id} id={`${id}-l`}>
          {label}
        </label>
        {children({ id, describedBy })}
      </div>
      {(error || hint) && (
        <span id={describedBy} className={error ? "field-error" : "field-hint"}>
          {error || hint}
        </span>
      )}
    </div>
  );
}

export function Progress({ value, label }: { value: number; label: string }) {
  return (
    <div
      className="progress"
      role="progressbar"
      aria-label={label}
      aria-valuenow={Math.round(value * 100)}
      aria-valuemin={0}
      aria-valuemax={100}
    >
      <span style={{ scale: `${Math.max(0, Math.min(1, value))} 1` }} />
    </div>
  );
}

export function Callout({
  tone = "warn",
  title,
  children,
  action,
}: {
  tone?: "err" | "warn" | "accent";
  title?: string;
  children?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className={`callout ${tone}`} role={tone === "err" ? "alert" : undefined}>
      {tone !== "accent" && <WarningCircle size={16} color={`var(--${tone})`} />}
      <div className="stack grow" style={{ gap: 4 }}>
        {title && <strong>{title}</strong>}
        {children && <div className="dim">{children}</div>}
        {action && <div style={{ marginTop: 6 }}>{action}</div>}
      </div>
    </div>
  );
}

/** Copies on click and says so in place, without a toast. */
export function CopyButton({
  text,
  label,
  small = true,
  children,
}: {
  text: string | (() => string);
  label?: string;
  small?: boolean;
  children?: ReactNode;
}) {
  const [done, setDone] = useState(false);
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async () => {
    await ipc.copyText(typeof text === "function" ? text() : text);
    setDone(true);
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setDone(false), 1200);
  };
  const icon = done ? <Check size={14} color="var(--ok)" /> : <Copy size={14} />;
  const name = done ? t("ui.copied") : (label ?? t("ui.copy"));
  return children ? (
    <Button small={small} icon={icon} onClick={copy}>
      {done ? t("ui.copied") : children}
    </Button>
  ) : (
    <IconButton small={small} icon={icon} label={name} onClick={copy} />
  );
}

/** Popover anchored to its trigger. Uses the native top layer, so light-dismiss and Esc come for free. */
export function Popover({
  trigger,
  children,
  align = "start",
  className = "",
}: {
  trigger: (props: { popoverTarget: string; ref: RefObject<HTMLButtonElement | null> }) => ReactNode;
  children: (close: () => void) => ReactNode;
  align?: "start" | "end";
  className?: string;
}) {
  const id = useId();
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  useLayoutEffect(() => {
    const p = pop.current;
    const b = btn.current;
    if (!open || !p || !b) return;
    const r = b.getBoundingClientRect();
    const { offsetWidth: w, offsetHeight: h } = p;
    const left = align === "end" ? r.right - w : r.left;
    p.style.left = `${Math.max(8, Math.min(left, innerWidth - w - 8))}px`;
    const below = r.bottom + h + 8 < innerHeight || r.top < h;
    p.style.top = `${below ? r.bottom : r.top - h - 8}px`;
    p.querySelector<HTMLElement>("[autofocus], button, input, select")?.focus();
  }, [open, align]);
  return (
    <>
      {trigger({ popoverTarget: id, ref: btn })}
      <div
        ref={pop}
        id={id}
        popover="auto"
        className={`popover ${className}`}
        onToggle={(e) => setOpen(e.newState === "open")}
      >
        {open && children(() => pop.current?.hidePopover())}
      </div>
    </>
  );
}

export interface MenuItem {
  label: string;
  icon?: ReactNode;
  onClick: () => void;
  danger?: boolean;
  disabled?: boolean;
  separator?: boolean;
}

export function Menu({
  label,
  icon,
  items,
  children,
  align = "end",
}: {
  label: string;
  icon?: ReactNode;
  items: MenuItem[];
  children?: ReactNode;
  align?: "start" | "end";
}) {
  const keys = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const list = [...e.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: list.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    list[(to + list.length) % list.length]?.focus();
  };
  return (
    <Popover
      align={align}
      trigger={(p) =>
        children ? (
          <Button {...p} icon={icon}>
            {children}
            <CaretDown size={12} />
          </Button>
        ) : (
          <IconButton {...p} label={label} icon={icon} />
        )
      }
    >
      {(close) => (
        <div role="menu" aria-label={label} onKeyDown={keys}>
          {items.map((it) => (
            <div key={it.label}>
              {it.separator && <div className="menu-sep" />}
              <button
                type="button"
                role="menuitem"
                className={`menu-item ${it.danger ? "danger" : ""}`}
                disabled={it.disabled}
                onClick={() => {
                  close();
                  it.onClick();
                }}
              >
                {it.icon}
                {it.label}
              </button>
            </div>
          ))}
        </div>
      )}
    </Popover>
  );
}

export function Dialog({
  title,
  onClose,
  children,
  footer,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
  }, []);
  return (
    <dialog ref={ref} className="dialog" aria-label={title} onClose={onClose} onCancel={onClose}>
      <div className="dialog-body">
        <h2>{title}</h2>
        {children}
      </div>
      {footer && <div className="dialog-foot">{footer}</div>}
    </dialog>
  );
}

/** One tooltip for the whole app, driven by `data-tip`. Appears after a pause, at once on keyboard focus. */
export function TooltipLayer() {
  const [tip, setTip] = useState<{ text: string; rect: DOMRect } | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let timer = 0;
    let current: Element | null = null;
    const show = (el: Element, delay: number) => {
      if (el === current) return;
      current = el;
      clearTimeout(timer);
      timer = window.setTimeout(() => {
        const text = el.getAttribute("data-tip");
        if (text && el.isConnected) setTip({ text, rect: el.getBoundingClientRect() });
      }, delay);
    };
    const hide = () => {
      clearTimeout(timer);
      current = null;
      setTip(null);
    };
    const over = (e: Event) => {
      const el = (e.target as Element).closest?.("[data-tip]");
      if (el) show(el, 450);
      else if (current) hide();
    };
    const focus = (e: Event) => {
      const el = (e.target as Element).closest?.("[data-tip]");
      if (el?.matches(":focus-visible")) show(el, 0);
    };
    addEventListener("pointerover", over);
    addEventListener("focusin", focus);
    for (const e of ["focusout", "pointerdown", "keydown", "scroll"]) addEventListener(e, hide, true);
    return () => {
      hide();
      removeEventListener("pointerover", over);
      removeEventListener("focusin", focus);
      for (const e of ["focusout", "pointerdown", "keydown", "scroll"]) removeEventListener(e, hide, true);
    };
  }, []);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!tip || !el) return;
    const x = tip.rect.left + tip.rect.width / 2 - el.offsetWidth / 2;
    el.style.left = `${Math.max(6, Math.min(x, innerWidth - el.offsetWidth - 6))}px`;
    const below = tip.rect.bottom + 6;
    el.style.top = `${below + el.offsetHeight > innerHeight - 6 ? tip.rect.top - el.offsetHeight - 6 : below}px`;
  }, [tip]);
  return tip ? (
    <div ref={ref} className="tooltip" aria-hidden>
      {tip.text}
    </div>
  ) : null;
}
