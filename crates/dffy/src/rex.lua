-- dffy's actions in Rex's command palette, each on the repository of the
-- focused pane. `dffy rex install` writes this file and loads it from
-- init.lua with setup{ bin = <the dffy that wrote it> }, as Rex runs
-- commands with its server's PATH, which may not have dffy. With a review
-- plugin, setup also gets review = { command = <its command>, title = <its
-- nouns> }.

local M = {}

local TERMINAL = "com.superlogical.terminal"

-- What dffy --name-status prints for each of the JSON form's statuses.
local LETTERS = {
  added = "A", deleted = "D", modified = "M", renamed = "R",
  type_changed = "T", unmerged = "U", untracked = "?",
}

-- rex.ui.pick takes at most this many items.
local MAX_ITEMS = 2000

local function trim(s)
  return s:match("^%s*(.-)%s*$")
end

-- The directory of the focused pane: its foreground program's, else the
-- one its shell last reported, a file:// URL when it came through OSC 7.
local function pane_directory(ctx)
  local process = rex.block.call(TERMINAL, "process", { block_id = ctx.block_id })
  if process and process.foreground and process.foreground.cwd then
    return process.foreground.cwd
  end
  local reported = rex.block.call(TERMINAL, "pwd", { block_id = ctx.block_id })
  if reported and reported.pwd then
    local dir = reported.pwd:gsub("^file://[^/]*", ""):gsub("%%(%x%x)", function(hex)
      return string.char(tonumber(hex, 16))
    end)
    if dir ~= "" then return dir end
  end
  error("dffy: the focused pane has no working directory", 0)
end

-- git's output, trimmed, or nil when it fails.
local function git(dir, args)
  local argv = { "git" }
  for _, arg in ipairs(args) do argv[#argv + 1] = arg end
  local r, err = rex.exec(argv, { cwd = dir, timeout = 10 })
  if r == nil then error("dffy: can't run git: " .. err, 0) end
  if r.ok then return trim(r.stdout) end
end

-- The root of the focused pane's repository, where dffy runs: the paths it
-- prints are from there. Checked first, as a dffy that fails in a new split
-- closes it before its error can be read.
local function repository(ctx)
  local dir = pane_directory(ctx)
  local root = git(dir, { "rev-parse", "--show-toplevel" })
  if not root then error("dffy: " .. dir .. " isn't in a git repository", 0) end
  return root
end

local function command(args)
  local argv = { M.bin }
  for _, arg in ipairs(args) do argv[#argv + 1] = arg end
  return argv
end

-- dffy's output; when it fails, the action fails with dffy's words.
local function dffy(dir, args)
  local r, err = rex.exec(command(args), { cwd = dir, timeout = 20 })
  if r == nil then error("dffy: " .. err, 0) end
  if not r.ok then
    local said = trim(r.stderr)
    error(said ~= "" and said or ("dffy " .. table.concat(args, " ") .. " failed"), 0)
  end
  return r.stdout
end

-- Whether one dffy viewer runs in `dir`, for dffy ctl to move.
local function viewer_runs(dir)
  local r, err = rex.exec(command({ "ctl", "state" }), { cwd = dir, timeout = 10 })
  if r == nil then error("dffy: " .. err, 0) end
  return r.ok
end

-- Opens dffy in a split beside the focused pane.
local function beside(ctx, dir, args)
  local _, err = rex.session.new_split{
    anchor_id = ctx.block_id,
    direction = "horizontal",
    side = "after",
    focus = true,
    layout = rex.layout.block{
      flavor = TERMINAL .. ".shell",
      options = { command = command(args), cwd = dir },
    },
  }
  if err ~= nil then error(err, 0) end
end

-- The default branch to compare with: the branch origin/HEAD names, else
-- main; nil when neither is there.
local function default_base(root)
  local base = git(root, { "symbolic-ref", "--short", "refs/remotes/origin/HEAD" })
    or "main"
  if git(root, { "rev-parse", "--verify", "--quiet", base .. "^{commit}" }) then
    return base
  end
end

function M.setup(opts)
  M.bin = opts.bin

  rex.action{
    category = "Dffy",
    name = "dffy_review",
    title = "Dffy: Review Changes",
    description = "Open dffy in a split on the repository's uncommitted changes, "
      .. "refreshing as files change.",
    run = function(ctx)
      beside(ctx, repository(ctx), { "--watch" })
    end,
  }

  rex.action{
    category = "Dffy",
    name = "dffy_review_branch",
    title = "Dffy: Review This Branch",
    description = "Open dffy in a split on what the branch changed since it left "
      .. "the default branch, uncommitted changes included.",
    run = function(ctx)
      local root = repository(ctx)
      local base = default_base(root)
      if not base then
        error("dffy: no default branch to compare with: origin/HEAD isn't set "
          .. "and there's no main", 0)
      end
      beside(ctx, root, { "diff", "--watch", "--merge-base", base })
    end,
  }

  rex.action{
    category = "Dffy",
    name = "dffy_since_checkpoint",
    title = "Dffy: Since Checkpoint",
    description = "Open dffy in a split on what changed since the latest checkpoint.",
    run = function(ctx)
      local root = repository(ctx)
      -- Fails without a checkpoint, before the split that would close on
      -- the same error.
      dffy(root, { "diff", "--since-checkpoint", "--name-only" })
      beside(ctx, root, { "diff", "--watch", "--since-checkpoint" })
    end,
  }

  if opts.review then
    rex.action{
      category = "Dffy",
      name = "dffy_reviews",
      title = "Dffy: " .. opts.review.title .. "…",
      description = "Open dffy " .. opts.review.command .. " in a split, which lists "
        .. "them through the review plugin.",
      run = function(ctx)
        beside(ctx, repository(ctx), { opts.review.command })
      end,
    }
  end

  rex.action{
    category = "Dffy",
    name = "dffy_checkpoint",
    title = "Dffy: Take Checkpoint",
    description = "Take a checkpoint of the working tree, for Since Checkpoint "
      .. "to show only what changes after it.",
    run = function(ctx)
      local number = trim(dffy(repository(ctx), { "checkpoint" }))
      return { checkpoint = tonumber(number) }
    end,
  }

  rex.action{
    category = "Dffy",
    name = "dffy_goto_file",
    title = "Dffy: Go to File…",
    description = "Pick a changed file and show it in the dffy viewer running "
      .. "in the repository, or in a new one in a split.",
    run = function(ctx)
      local root = repository(ctx)
      local items = {}
      for line in dffy(root, { "--json", "--name-status" }):gmatch("[^\n]+") do
        local file = rex.json.decode(line)
        if file and file.type == "file" and #items < MAX_ITEMS then
          items[#items + 1] = {
            id = file.path, icon = "document", detail = LETTERS[file.status],
          }
        end
      end
      if #items == 0 then error("dffy: no changes in " .. root, 0) end
      local path = rex.ui.pick{
        title = "Go to File", placeholder = "Filter changed files", items = items,
      }
      if path == nil then return end
      if viewer_runs(root) then
        dffy(root, { "ctl", "open", "--", path })
      else
        beside(ctx, root, { "--watch", "--goto=" .. path })
      end
    end,
  }

  rex.action{
    category = "Dffy",
    name = "dffy_goto_thread",
    title = "Dffy: Go to Thread…",
    description = "Pick a review thread of the current branch and show it in the "
      .. "dffy viewer running in the repository, or in a new one in a split.",
    run = function(ctx)
      local root = repository(ctx)
      local file = rex.json.decode(dffy(root, { "comments", "--json" }))
      local branch = git(root, { "symbolic-ref", "--short", "HEAD" })
      local items = {}
      for _, c in ipairs(file.comments) do
        -- A thread without a branch shows on every branch.
        local listed = c.branch == nil or c.branch == branch
        if c.in_reply_to == nil and listed and #items < MAX_ITEMS then
          local title = trim(c.text:match("[^\n]*"))
          local line = c.start and c.start[c.start_side or c.side]
          items[#items + 1] = {
            id = c.id,
            title = title ~= "" and title or nil,
            subtitle = c.path and line and (c.path .. ":" .. line) or c.path,
            icon = "tag",
            detail = c.resolved and "resolved" or "open",
          }
        end
      end
      if #items == 0 then error("dffy: no review threads on this branch", 0) end
      local id = rex.ui.pick{
        title = "Go to Thread", placeholder = "Filter threads", items = items,
      }
      if id == nil then return end
      if viewer_runs(root) then
        dffy(root, { "ctl", "focus", id })
      else
        -- The viewer finds only threads on the diff's files, so the
        -- branch's diff when there's a base to compare with.
        local base = default_base(root)
        if base then
          beside(ctx, root, { "diff", "--watch", "--thread", id, "--merge-base", base })
        else
          beside(ctx, root, { "--watch", "--thread", id })
        end
      end
    end,
  }
end

return M
