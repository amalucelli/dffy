// Vendor marks. Vector ones are inlined in their brand color, so they cost no
// request; the raster ones (Rex, Amp) are files. mise has a drawing per scheme:
// both are in its SVG, which shows the one for the page's scheme. As a file it
// would follow the system's in Safari.
import claude from '../icons/claude.svg?raw';
import github from '../icons/github.svg?raw';
import homebrew from '../icons/homebrew.svg?raw';
import mcp from '../icons/mcp.svg?raw';
import mise from '../icons/mise.svg?raw';
import openai from '../icons/openai.svg?raw';
import pi from '../icons/pi.svg?raw';

type Mark = { label: string; url: string } & ({ svg: string; color: string } | { src: string });

export const vendors = {
  claude: { svg: claude, color: '#d97757', label: 'Claude Code', url: 'https://claude.com/claude-code' },
  codex: { svg: openai, color: 'currentColor', label: 'Codex', url: 'https://openai.com/codex/' },
  github: { svg: github, color: 'currentColor', label: 'GitHub', url: 'https://github.com' },
  homebrew: { svg: homebrew, color: '#fbb040', label: 'Homebrew', url: 'https://brew.sh' },
  pi: { svg: pi, color: 'currentColor', label: 'Pi', url: 'https://pi.dev' },
  mcp: { svg: mcp, color: 'currentColor', label: 'MCP', url: 'https://modelcontextprotocol.io' },
  rex: { src: '/icons/rex.webp', label: 'Rex', url: 'https://www.superlogical.com/rex' },
  amp: { src: '/icons/amp.webp', label: 'Amp', url: 'https://ampcode.com' },
  mise: { svg: mise, color: 'light-dark(#000, #fff)', label: 'mise', url: 'https://mise.jdx.dev' },
} satisfies Record<string, Mark>;

export type Vendor = keyof typeof vendors;
