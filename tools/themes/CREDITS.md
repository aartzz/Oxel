# Themes that aren't GitHub's

`crates/ui/src/theme/schemes.rs` has the main colors of these themes. Thanks to the people who
made them. GitHub's own themes are credited in `tools/primer/LICENSE`.

| Theme | From | License |
|---|---|---|
| Catppuccin Latte, Frappé, Macchiato, Mocha | [catppuccin/catppuccin](https://github.com/catppuccin/catppuccin) | MIT, Copyright (c) 2021 Catppuccin |
| Nord | [nordtheme/nord](https://github.com/nordtheme/nord) | MIT, Copyright (c) 2016-present Sven Greb |
| Dracula, Alucard | [dracula/dracula-theme](https://github.com/dracula/dracula-theme) | MIT, Copyright (c) 2023 Dracula Theme |
| Darcula | [JetBrains/intellij-community](https://github.com/JetBrains/intellij-community) | Apache License 2.0, JetBrains |
| Gruvbox dark, light | [morhetz/gruvbox](https://github.com/morhetz/gruvbox) | MIT/X11, as its README says |
| Solarized dark, light | [altercation/solarized](https://github.com/altercation/solarized) | MIT, Copyright (c) 2011 Ethan Schoonover |
| Tokyo Night, Storm, light | [tokyo-night/tokyo-night-vscode-theme](https://github.com/tokyo-night/tokyo-night-vscode-theme) | MIT, Copyright (c) 2018-present Enkia |
| Rosé Pine, Moon, Dawn | [rose-pine/palette](https://github.com/rose-pine/palette) | MIT, Copyright (c) mvllow |
| One Dark, One Light | [atom/atom](https://github.com/atom/atom) | MIT, Copyright (c) 2016 GitHub Inc. |

**What Oxel changes:** a theme names about twenty colors and GitHub's pages use more than a
hundred, so the others are worked out from those. Text that is too faint to read on its
background gets lighter or darker, with the same hue. Colors a theme doesn't have were added to
suit it: a pink for Darcula, Nord, Tokyo Night, One Dark, Rosé Pine Moon and Dawn, a teal for
Dracula and Alucard, and some of the shades for lines, buttons and the header.

## The MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

The Apache License 2.0 is at <https://www.apache.org/licenses/LICENSE-2.0>.
