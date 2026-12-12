# Accessibility

The web interface aims to be usable by keyboard, readable in both themes and calm on small screens. It targets WCAG 2.1 AA but has not been formally audited against it.

## What is checked

`scripts/ui/check.mjs` runs in headless Chrome and covers:

- contrast of rendered text in light and dark themes
- keyboard use and visible focus
- accessible names for controls
- reduced motion
- tap target sizes on phones
- no sideways scrolling from 320 to 1440 px

States use shapes and words as well as colour.

## Known limitations

- Only Chrome has been tested, not Firefox or Safari.
- No screen reader has been used, so how it sounds is unverified.
- The public status page does not flag servers that are over an alert limit.

## Reporting a barrier

Open an [issue](https://github.com/Zxce3/suar/issues/new/choose) and say which page, what you were trying to do, and your browser and assistive technology.
