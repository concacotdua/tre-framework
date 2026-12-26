import "@tre/motion";
import { Icon } from "@tre/icons";
import { Button, Form } from "@tre/ui";

export default function NotesLayout() {
  return <div id="notes-layout" class="dots-workspace">
    <div class="dots-session">
      <Form action="/logout" native label="Session"><Button><Icon name="lock" size={16} /> Sign out</Button></Form>
    </div>
    <Slot />
  </div>;
}
