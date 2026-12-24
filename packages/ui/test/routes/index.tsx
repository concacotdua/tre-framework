import { AppShell, Button, Card, DataTable, Dialog, Field, Input, Navigation, SmartForm, Textarea } from "@tre/ui/ui.view.tsx";

export default function Gallery() {
  return (
    <AppShell id="kit-check">
      <Navigation label="Component preview"><a href="#controls">Controls</a></Navigation>
      <main>
        <Card labelledBy="controls">
          <h1 id="controls">UI controls</h1>
          <SmartForm action="/" labelledBy="controls">
            <Field id="title" label="Title"><Input id="title" name="title" required={true} maxLength={80} /></Field>
            <Field id="body" label="Note"><Textarea id="body" name="body" rows={4} /></Field>
            <Button type="button">Enabled by default</Button>
            <Button type="button" disabled={false}>Explicitly enabled</Button>
            <Button type="button" disabled={true}>Disabled</Button>
          </SmartForm>
        </Card>
        <DataTable caption="Notes">
          <thead><tr><th scope="col">Title</th></tr></thead>
          <tbody><tr><td>Trace request</td></tr></tbody>
        </DataTable>
        <button type="button" commandfor="sample-dialog" command="show-modal">Open note</button>
        <Dialog id="sample-dialog" title="Note details" closeLabel="Close"><p>Trace request</p></Dialog>
      </main>
    </AppShell>
  );
}
