export const ProductCard = component$((props) => {
  const comparison = useSignal("Not selected");
  const preview = useSignal("Closed");
  const variant = useSignal("Small");
  return (
    <article class="product">
      <p class="category">{props.category}</p>
      <h2><a href={props.url}>{props.name}</a></h2>
      <p class="price">{props.price}</p>
      <div class="controls">
        <button data-action="compare" onClick$={() => { comparison.value = comparison.value === "Selected" ? "Not selected" : "Selected"; }}>Compare</button>
        <output data-result="compare">{comparison.value}</output>
        <button onClick$={() => { preview.value = preview.value === "Closed" ? "Available for pickup" : "Closed"; }}>Check pickup</button>
        <output data-result="preview">{preview.value}</output>
        <button onClick$={() => { variant.value = variant.value === "Small" ? "Large" : "Small"; }}>Change size</button>
        <output data-result="variant">{variant.value}</output>
      </div>
    </article>
  );
});
