import { QueryClientProvider } from "@tanstack/react-query";
import { HeadContent, Outlet, Scripts, createRootRouteWithContext } from "@tanstack/react-router";

export const Route = createRootRouteWithContext()({
  head: () => ({ meta: [{ charSet: "utf-8" }, { title: "Cart" }] }),
  component: Root,
});

function Root() {
  const { queryClient } = Route.useRouteContext();
  return <html lang="en"><head><HeadContent /></head><body>
    <QueryClientProvider client={queryClient}><Outlet /></QueryClientProvider><Scripts />
  </body></html>;
}
