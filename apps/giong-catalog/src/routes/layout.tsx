import "./catalog.css";

export default function CatalogLayout() {
  return (
    <div class="site">
      <a class="skip-link" href="#main-content">Skip to content</a>
      <header class="header"><a class="brand" href="/">Gióng Catalog</a></header>
      <Slot />
      <footer class="footer"><a href="https://github.com/giong-run/Giong">Gióng on GitHub</a></footer>
    </div>
  );
}
