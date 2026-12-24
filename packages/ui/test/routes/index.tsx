import { AppShell, Button, Card, Dialog, Field, Input, Navigation, Table, Textarea, Toast } from "@tre/ui/ui.view.tsx";

export default function Gallery() {
  return (
    <AppShell id="kit-check">
      <Navigation label="Component preview"><a href="#controls">Controls</a></Navigation>
      <main>
        <Card labelledBy="controls">
          <h1 id="controls">UI controls</h1>
          <Field id="title" label="Title"><Input id="title" name="title" required={true} maxLength={80} /></Field>
          <Field id="body" label="Note"><Textarea id="body" name="body" rows={4} /></Field>
          <Button type="button">Enabled by default</Button>
          <Button type="button" disabled={false}>Explicitly enabled</Button>
          <Button type="button" disabled={true}>Disabled</Button>
        </Card>
        <Table caption="Notes">
          <thead><tr><th scope="col">Title</th></tr></thead>
          <tbody><tr><td>Trace request</td></tr></tbody>
        </Table>
        <button type="button" commandfor="sample-dialog" command="show-modal">Open note</button>
        <Dialog id="sample-dialog" title="Note details" closeLabel="Close"><p>Trace request</p></Dialog>
        <Toast>Note saved</Toast>
      </main>
    </AppShell>
  );
}
