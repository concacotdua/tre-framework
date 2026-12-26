export function Form(props: { action?: string; id?: string; formKey?: string | number; labelledBy?: string; label?: string; children?: unknown }) {
  return <form id={props.id} method="post" action={props.action}
    aria-labelledby={props.labelledBy} tre:enhance><Slot /></form>;
}

export function Field(props: { id?: string; label: string; name?: string; required?: boolean; maxLength?: number;
  as?: "input" | "textarea"; rows?: number; placeholder?: string; preserveDraft?: boolean; children?: unknown }) {
  return <div><label for={props.id}>{props.label}</label><Slot /></div>;
}

export function Button(props: { type?: "button" | "submit" | "reset"; disabled?: boolean; children?: unknown }) {
  return <button type={props.type} disabled={props.disabled}><Slot /></button>;
}

export function Dialog(props: { id: string; title: string; closeLabel: string; open?: boolean; className?: string; buttonClass?: string; state?: string; children?: unknown }) {
  return <dialog class={props.className} id={props.id} aria-labelledby={`${props.id}-title`}
    data-tre-headless="dialog" data-state={props.state} open={props.open}>
    <h2 id={`${props.id}-title`}>{props.title}</h2>
    <Slot />
    <form method="dialog"><button class={props.buttonClass} type="submit">{props.closeLabel}</button></form>
  </dialog>;
}

export function Popover(props: { id: string; label: string; className?: string; children?: unknown }) {
  return <div class={props.className} id={props.id} aria-label={props.label} role="group"
    popover="auto" data-tre-headless="popover" data-state="closed"><Slot /></div>;
}

export function Tabs(props: { label: string; className?: string; children?: unknown }) {
  return <nav class={props.className} aria-label={props.label}><Slot /></nav>;
}

export function Tab(props: { href: string; current?: boolean; ariaCurrent?: string; children?: unknown }) {
  return <a href={props.href} aria-current={props.ariaCurrent} tre:nav><Slot /></a>;
}

export function Toast(props: { message?: string; closeLabel?: string; duration?: number; className?: string; flash?: boolean; hidden?: boolean }) {
  return <output class={props.className} role="status" data-tre-headless="toast" data-state="open"
    data-tre-duration={props.duration} data-tre-flash={props.flash} hidden={props.hidden}>{props.message}
    <button type="button" hidden data-tre-dismiss>{props.closeLabel}</button>
  </output>;
}

export function ConfirmAction(props: { href: string; dialogId: string; className?: string; children?: unknown }) {
  return <a class={props.className} href={props.href} data-tre-headless="confirm"
    data-tre-dialog={props.dialogId}><Slot /></a>;
}
