// Public codec API; the generated release browser kernel uses only the decoder.
export { TAG, type SnapshotEntry } from "./snapshot-schema.ts";
export { base64urlToBytes, decodeSnapshot } from "./snapshot-decode.ts";
export { bytesToBase64url, encodeSnapshot } from "./snapshot-encode.ts";
