export default function Home() {
  return (
    <main id="main-content" class="dots-main dots-home" tabindex="-1">
      <h1>Tre Dots</h1>
      <p>A notebook built with Tre and PostgreSQL.</p>
      <a class="tre-ui-button dots-home-link" href="/notes" tre:nav>Open notebook <span aria-hidden="true">→</span></a>
    </main>
  );
}
