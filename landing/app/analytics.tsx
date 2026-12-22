"use client";

import { Analytics } from "@vercel/analytics/next";

export default function PageAnalytics() {
  return (
    <Analytics
      beforeSend={(event) => {
        const url = new URL(event.url, location.origin);
        url.search = "";
        url.hash = "";
        return { ...event, url: url.href };
      }}
    />
  );
}
