"use server";

import { changeQuantity } from "../../../../shared/cart.server.js";

export async function saveQuantity(payload) {
  return changeQuantity(payload);
}
