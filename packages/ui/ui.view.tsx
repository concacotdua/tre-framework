import "./ui.css";
import { Dialog as NativeDialog, Popover as NativePopover, Tabs as NativeTabs,
  Tab as NativeTab, Toast as NativeToast, ConfirmAction as NativeConfirm } from "@tre/headless";

export function AppShell(props: { id: string; children?: unknown }) {
  return <div id={props.id} class="tre-ui-shell"><Slot /></div>;
}

export function Navigation(props: { label: string; children?: unknown }) {
  return <nav class="tre-ui-nav" aria-label={props.label}><Slot /></nav>;
}

export function Button(props: {
  type?: "button" | "submit" | "reset";
  variant?: "primary" | "secondary" | "outline" | "ghost" | "danger" | (string & {});
  disabled?: boolean;
  children?: unknown;
}) {
  return <button class="tre-ui-button" type={props.type} data-variant={props.variant} disabled={props.disabled}><Slot /></button>;
}

export function Field(props: { id?: string; label: string; name?: string; required?: boolean; maxLength?: number; value?: string;
  as?: "input" | "textarea"; rows?: number; placeholder?: string; preserveDraft?: boolean; children?: unknown }) {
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

export function Card(props: { labelledBy?: string; title?: string; children?: unknown }) {
  return <section class="tre-ui-card" aria-labelledby={props.labelledBy}><Slot /></section>;
}

export function DataTable(props: { caption: string; children?: unknown }) {
  return (
    <div class="tre-ui-table-wrap" role="region" aria-label={props.caption} tabindex="0">
      <table class="tre-ui-table"><caption>{props.caption}</caption><Slot /></table>
    </div>
  );
}

export function Dialog(props: { id: string; title: string; closeLabel: string; open?: boolean; children?: unknown }) {
  return <NativeDialog id={props.id} title={props.title} closeLabel={props.closeLabel}
    open={props.open} className="tre-ui-dialog" buttonClass="tre-ui-button"><Slot /></NativeDialog>;
}

export function Popover(props: { id: string; label: string; children?: unknown }) {
  return <NativePopover id={props.id} label={props.label} className="tre-ui-popover"><Slot /></NativePopover>;
}

export function Tabs(props: { label: string; children?: unknown }) {
  return <NativeTabs label={props.label} className="tre-ui-nav"><Slot /></NativeTabs>;
}

export function Tab(props: { href: string; current?: boolean; children?: unknown }) {
  return <NativeTab href={props.href} current={props.current}><Slot /></NativeTab>;
}

export function Toast(props: { message?: string; closeLabel?: string; duration?: number }) {
  return <NativeToast message={props.message} closeLabel={props.closeLabel}
    duration={props.duration} className="tre-ui-toast" />;
}

export function ConfirmAction(props: { href: string; dialogId: string; children?: unknown }) {
  return <NativeConfirm href={props.href} dialogId={props.dialogId} className="tre-ui-confirm"><Slot /></NativeConfirm>;
}

export function SmartForm(props: { action: string; labelledBy: string; children?: unknown }) {
  return <form class="tre-ui-form" method="post" action={props.action} aria-labelledby={props.labelledBy} tre:enhance><Slot /></form>;
}

export function Form(props: { action?: string; id?: string; formKey?: string | number; labelledBy?: string; label?: string; native?: boolean; children?: unknown }) {
  return <form class="tre-ui-form" id={props.id} method="post" action={props.action}
    aria-labelledby={props.labelledBy} data-tre-native={props.native} tre:enhance><Slot /></form>;
}
