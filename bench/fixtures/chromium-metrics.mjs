/** Counts bytes received by Chromium for completed HTTP requests. */
export async function chromiumTransfer(context, page) {
  const session = await context.newCDPSession(page);
  const pending = new Map();
  const totals = { totalBytes: 0, documentBytes: 0, scriptBytes: 0 };
  session.on("Network.responseReceived", ({ requestId, type, response }) => {
    if (response.url.startsWith("http://") || response.url.startsWith("https://")) {
      pending.set(requestId, type);
    }
  });
  session.on("Network.loadingFinished", ({ requestId, encodedDataLength }) => {
    const type = pending.get(requestId);
    pending.delete(requestId);
    if (!type) return;
    totals.totalBytes += encodedDataLength;
    if (type === "Document") totals.documentBytes += encodedDataLength;
    if (type === "Script") totals.scriptBytes += encodedDataLength;
  });
  session.on("Network.loadingFailed", ({ requestId }) => pending.delete(requestId));
  await session.send("Network.enable");
  return async () => {
    // Flush events already queued on this Chromium connection.
    await session.send("Page.getFrameTree");
    return { ...totals };
  };
}
