export default function RunPlayer() {
  return (
    <main>
      <h1>Rendered clip</h1>
      <video controls preload="metadata">
        <source src="/media/runs/0123456789abcdef0123456789abcdef/v1/cut.webm" type='video/webm; codecs="vp8"' />
        <source src="/media/runs/0123456789abcdef0123456789abcdef/v1/cut.mp4" type="video/mp4" />
      </video>
    </main>
  );
}
