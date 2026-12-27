export function localeSnapshot(realm) {
  const {locale, timeZone} = new realm.Intl.DateTimeFormat().resolvedOptions();
  return {locale, timeZone};
}

export function snapshot(realm) {
  const nav = realm.navigator;
  return {
    ...localeSnapshot(realm),
    userAgent: nav.userAgent,
    platform: nav.platform,
    language: nav.language,
    languages: Array.from(nav.languages),
    hardwareConcurrency: nav.hardwareConcurrency,
  };
}
