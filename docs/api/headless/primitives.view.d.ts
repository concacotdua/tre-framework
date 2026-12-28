export declare function Form(props: {
    action?: string;
    id?: string;
    formKey?: string | number;
    labelledBy?: string;
    label?: string;
    children?: unknown;
}): unknown;
export declare function Field(props: {
    id?: string;
    label: string;
    name?: string;
    required?: boolean;
    maxLength?: number;
    as?: "input" | "textarea";
    rows?: number;
    placeholder?: string;
    preserveDraft?: boolean;
    children?: unknown;
}): unknown;
export declare function Button(props: {
    type?: "button" | "submit" | "reset";
    disabled?: boolean;
    children?: unknown;
}): unknown;
export declare function Dialog(props: {
    id: string;
    title: string;
    closeLabel: string;
    open?: boolean;
    className?: string;
    buttonClass?: string;
    state?: string;
    children?: unknown;
}): unknown;
export declare function Popover(props: {
    id: string;
    label: string;
    className?: string;
    children?: unknown;
}): unknown;
export declare function Tabs(props: {
    label: string;
    className?: string;
    children?: unknown;
}): unknown;
export declare function Tab(props: {
    href: string;
    current?: boolean;
    ariaCurrent?: string;
    children?: unknown;
}): unknown;
export declare function Toast(props: {
    message?: string;
    closeLabel?: string;
    duration?: number;
    className?: string;
    flash?: boolean;
    hidden?: boolean;
}): unknown;
export declare function ConfirmAction(props: {
    href: string;
    dialogId: string;
    className?: string;
    children?: unknown;
}): unknown;
