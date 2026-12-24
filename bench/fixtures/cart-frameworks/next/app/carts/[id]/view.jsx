"use client";

import { useCallback, useState } from "react";
import { Cart, mergeCart } from "../../../../shared/cart-ui.jsx";
import { saveQuantity } from "./actions.js";

export function CartView({ initial }) {
  const [cart, setCart] = useState(initial);
  const save = useCallback(async (payload) => {
    const result = await saveQuantity(payload);
    if (result.status === 200) setCart((current) => mergeCart(current, result));
    return result;
  }, []);
  return <Cart cart={cart} save={save} />;
}
