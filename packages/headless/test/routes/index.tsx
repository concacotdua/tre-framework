import { Button, ConfirmAction, Dialog, Field, Form, Popover, Tab, Tabs, Toast } from "@tre/headless";

export function get(ctx) {
  return { archive: ctx.query.tab === "archive" };
}

export async function post(ctx) {
  if (!ctx.form.all().title.trim()) {
    return { status: 422, errors: { title: "Enter a title." } };
  }
  return ctx.flash("/", "Saved.");
}

export default function Settings(props) {
  return <main>
    <h1>Workspace settings</h1>
    <Toast />
    <Tabs label="Workspace">
      <Tab href="/" current={!props.archive}>Settings</Tab>
      <Tab href="/?tab=archive" current={props.archive}>Archive</Tab>
    </Tabs>
    {props.archive ? <p>Archived projects</p> : <p>Workspace preferences</p>}
    <button type="button" popovertarget="workspace-menu">Workspace menu</button>
    <Popover id="workspace-menu" label="Workspace menu">
      <a href="/?tab=archive">Archive</a><a href="/confirm">Confirm settings</a>
    </Popover>
    <ConfirmAction href="/confirm" dialogId="confirm">Review settings</ConfirmAction>
    <Dialog id="confirm" title="Confirm settings" closeLabel="Cancel">
      <Form label="Submit settings">
        <Field name="title" label="Title" required />
        <Button>Save settings</Button>
      </Form>
    </Dialog>
  </main>;
}
