import PageAnalytics from "./analytics";
import type { Metadata } from "next";
import { site, title, description } from "./site";
import "./style.css";
export const metadata: Metadata = {
  metadataBase: site,
  title,
  description,
  alternates: site ? { canonical: site } : undefined,
  icons: { icon: "/mark.svg" },
  openGraph: {
    type: "website",
    siteName: "blur",
    title,
    description,
    locale: "ko_KR",
    url: site,
  },
  twitter: { card: "summary_large_image", title, description },
};
export default function Layout({ children }: { children: React.ReactNode }) {
  const schema = {
    "@context": "https://schema.org",
    "@type": "SoftwareApplication",
    name: "blur",
    description,
    applicationCategory: "MultimediaApplication",
    operatingSystem: "Windows, macOS",
    url: site?.href,
    sameAs: "https://github.com/jureuk7/blur",
  };
  return (
    <html lang="ko">
      <body id="home">
        <script
          type="application/ld+json"
          dangerouslySetInnerHTML={{
            __html: JSON.stringify(schema).replace(/</g, "\\u003c"),
          }}
        />
        {children}
        {process.env.VERCEL_ENV === "production" && <PageAnalytics />}
      </body>
    </html>
  );
}
