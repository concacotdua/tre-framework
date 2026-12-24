import { useCallback } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { createFileRoute, notFound } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";
import { Cart, mergeCart } from "../../../shared/cart-ui.jsx";
import { changeQuantity, readCart } from "../../../shared/cart.server.js";

const getCart = createServerFn({ method: "GET" })
  .validator((data) => String(data))
  .handler(({ data }) => readCart(data));

const saveQuantity = createServerFn({ method: "POST" })
  .validator((data) => String(data))
  .handler(({ data }) => changeQuantity(data));

export const Route = createFileRoute("/carts/$id")({
  loader: async ({ params }) => {
    const cart = await getCart({ data: params.id });
    if (!cart) throw notFound();
    return cart;
  },
  component: CartView,
});

function CartView() {
  const { id } = Route.useParams();
  const initial = Route.useLoaderData();
  const { queryClient } = Route.useRouteContext();
  const key = ["cart", id];
  const { data: cart } = useQuery({ queryKey: key, queryFn: () => getCart({ data: id }), initialData: initial, staleTime: Infinity });
  const { mutateAsync } = useMutation({
    mutationFn: (data) => saveQuantity({ data }),
    onSuccess: (updated) => {
      if (updated.status === 200) queryClient.setQueryData(key, (current) => mergeCart(current, updated));
    },
  });
  const save = useCallback((payload) => mutateAsync(payload), [mutateAsync]);
  return <Cart cart={cart} save={save} />;
}
