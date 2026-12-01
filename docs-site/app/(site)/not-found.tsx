import Link from 'next/link';

export default function NotFound() {
  return (
    <article className="article">
      <header className="docs-header">
        <h1>Page not found</h1>
        <p className="tagline">The page you requested does not exist on enquadre.micr.dev.</p>
      </header>

      <p>
        Return to the <Link href="/">overview</Link>, browse <Link href="/install/">downloads</Link>
        , or read the <a href="/docs/">documentation</a>.
      </p>
    </article>
  );
}
