export const ProductDetail = component$((props) => {
  const quantity = useSignal(1);
  return (
    <article data-revision={props.revision}>
      <h2>{props.title}</h2>
      <p>Preview quantity <output>{quantity.value}</output></p>
      <button onClick$={() => { quantity.value++; }}>Increase preview quantity</button>
    </article>
  );
});
