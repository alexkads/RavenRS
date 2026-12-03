export const siteUrl = (process.env.RAVENRS_SITE_URL || "https://alexkads.github.io/RavenRS").replace(/\/$/, "");
export const base = new URL(siteUrl).pathname.replace(/\/$/, "");
export const publicPath = (path = "") => `${base}/${path}`;
