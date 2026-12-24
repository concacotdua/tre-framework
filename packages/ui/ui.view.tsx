import "./ui.css";

export function AppShell(props: { id: string; children?: unknown }) {
  return <div id={props.id} class="tre-ui-shell"><Slot /></div>;
}

export function Navigation(props: { label: string; children?: unknown }) {
  return <nav class="tre-ui-nav" aria-label={props.label}><Slot /></nav>;
}

export function Button(props: { type: "button" | "submit" | "reset"; disabled?: boolean; children?: unknown }) {
  return <button class="tre-ui-button" type={props.type} disabled={props.disabled}><Slot /></button>;
}

export function Field(props: { id: string; label: string; children?: unknown }) {
  return (
    <div class="tre-ui-field">
      <label for={props.id}>{props.label}</label>
      <Slot />
    </div>
  );
}

export function Input(props: {
  id: string; name: string; placeholder?: string; required?: boolean; maxLength?: number;
  describedBy?: string; invalid?: "true" | "false"; value?: string;
}) {
  return (
    <input class="tre-ui-control" id={props.id} name={props.name} placeholder={props.placeholder}
      required={props.required} maxlength={props.maxLength} aria-describedby={props.describedBy}
      aria-invalid={props.invalid} value={props.value} />
  );
}

export function Textarea(props: {
  id: string; name: string; placeholder?: string; required?: boolean; maxLength?: number;
  describedBy?: string; invalid?: "true" | "false"; rows?: number; value?: string;
}) {
  return (
    <textarea class="tre-ui-control" id={props.id} name={props.name} placeholder={props.placeholder}
      required={props.required} maxlength={props.maxLength} rows={props.rows}
      aria-describedby={props.describedBy} aria-invalid={props.invalid}>{props.value}</textarea>
  );
}

export function Card(props: { labelledBy: string; children?: unknown }) {
  return <section class="tre-ui-card" aria-labelledby={props.labelledBy}><Slot /></section>;
}

export function DataTable(props: { caption: string; children?: unknown }) {
  return (
    <div class="tre-ui-table-wrap" role="region" aria-label={props.caption} tabindex="0">
      <table class="tre-ui-table"><caption>{props.caption}</caption><Slot /></table>
    </div>
  );
}

export function Dialog(props: { id: string; title: string; closeLabel: string; children?: unknown }) {
  return (
    <dialog class="tre-ui-dialog" id={props.id} aria-labelledby={`${props.id}-title`}>
      <h2 id={`${props.id}-title`}>{props.title}</h2>
      <Slot />
      <form method="dialog">
        <button class="tre-ui-button" type="submit">{props.closeLabel}</button>
      </form>
    </dialog>
  );
}

export function SmartForm(props: { action: string; labelledBy: string; children?: unknown }) {
  return <form class="tre-ui-form" method="post" action={props.action} aria-labelledby={props.labelledBy} tre:enhance><Slot /></form>;
}
