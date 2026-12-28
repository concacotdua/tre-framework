import "./ui.css";
export declare function AppShell(props: {
    id: string;
    children?: unknown;
}): unknown;
export declare function Navigation(props: {
    label: string;
    children?: unknown;
}): unknown;
export declare function Button(props: {
    type?: "button" | "submit" | "reset";
    variant?: "primary" | "secondary" | "outline" | "ghost" | "danger" | (string & {});
    disabled?: boolean;
    children?: unknown;
}): unknown;
export declare function Field(props: {
    id?: string;
    label: string;
    name?: string;
    required?: boolean;
    maxLength?: number;
    value?: string;
    as?: "input" | "textarea";
    rows?: number;
    placeholder?: string;
    preserveDraft?: boolean;
    children?: unknown;
}): unknown;
export declare function Input(props: {
    id: string;
    name: string;
    placeholder?: string;
    required?: boolean;
    maxLength?: number;
    describedBy?: string;
    invalid?: "true" | "false";
    value?: string;
}): unknown;
export declare function Textarea(props: {
    id: string;
    name: string;
    placeholder?: string;
    required?: boolean;
    maxLength?: number;
    describedBy?: string;
    invalid?: "true" | "false";
    rows?: number;
    value?: string;
}): unknown;
export declare function Card(props: {
    labelledBy?: string;
    title?: string;
    children?: unknown;
}): unknown;
export declare function DataTable(props: {
    caption: string;
    children?: unknown;
}): unknown;
export declare function Dialog(props: {
    id: string;
    title: string;
    closeLabel: string;
    open?: boolean;
    children?: unknown;
}): unknown;
export declare function Popover(props: {
    id: string;
    label: string;
    children?: unknown;
}): unknown;
export declare function Tabs(props: {
    label: string;
    children?: unknown;
}): unknown;
export declare function Tab(props: {
    href: string;
    current?: boolean;
    children?: unknown;
}): unknown;
export declare function Toast(props: {
    message?: string;
    closeLabel?: string;
    duration?: number;
}): unknown;
export declare function ConfirmAction(props: {
    href: string;
    dialogId: string;
    children?: unknown;
}): unknown;
export declare function SmartForm(props: {
    action: string;
    labelledBy: string;
    children?: unknown;
}): unknown;
export declare function Form(props: {
    action?: string;
    id?: string;
    formKey?: string | number;
    labelledBy?: string;
    label?: string;
    native?: boolean;
    children?: unknown;
}): unknown;
