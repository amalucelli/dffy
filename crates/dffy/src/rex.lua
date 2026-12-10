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

-- The label of the pane Toggle floats, which it finds it by.
local LABEL = "dffy"

local function trim(s)
  return s:match("^%s*(.-)%s*$")
end

local function first_line(s)
  return trim(s:match("[^\n]*"))
end

-- The directory of a pane: its foreground program's, else the one its
-- shell last reported, a file:// URL when it came through OSC 7.
local function pane_directory(block_id)
  local process = rex.block.call(TERMINAL, "process", { block_id = block_id })
  if process and process.foreground and process.foreground.cwd then
    return process.foreground.cwd
  end
  local reported = rex.block.call(TERMINAL, "pwd", { block_id = block_id })
  if reported and reported.pwd then
    local dir = reported.pwd:gsub("^file://[^/]*", ""):gsub("%%(%x%x)", function(hex)
      return string.char(tonumber(hex, 16))
    end)
    if dir ~= "" then return dir end
  end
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
  local dir = pane_directory(ctx.block_id)
  if not dir then error("dffy: the focused pane has no working directory", 0) end
  local root = git(dir, { "rev-parse", "--show-toplevel" })
  if not root then error("dffy: " .. dir .. " isn't in a git repository", 0) end
  return root
end

local function command(args)
  local argv = { M.bin }
  for _, arg in ipairs(args) do argv[#argv + 1] = arg end
  return argv
end

-- dffy's output, given `stdin`; when it fails, the action fails with
-- dffy's words.
local function dffy(dir, args, stdin)
  local r, err = rex.exec(command(args), { cwd = dir, timeout = 20, stdin = stdin })
  if r == nil then error("dffy: " .. err, 0) end
  if not r.ok then
    local said = trim(r.stderr)
    error(said ~= "" and said or ("dffy " .. table.concat(args, " ") .. " failed"), 0)
  end
  return r.stdout
end

-- dffy ctl's output, or nil when it fails.
local function ctl(dir, args)
  local r, err = rex.exec(command({ "ctl", unpack(args) }), { cwd = dir, timeout = 10 })
  if r == nil then error("dffy: " .. err, 0) end
  if r.ok then return r.stdout end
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

-- Opens a floating pane over a window's others. Returns the new layer.
local function float(window, options, label, focus)
  local layer, err = rex.session.new_layer{
    window_id = window.window_id,
    bounds = { 0.02, 0.02, 0.96, 0.96 },
    focus = focus,
    layout = {
      block = { flavor = TERMINAL .. ".shell", label = label, options = options },
    },
  }
  if layer == nil then error(err, 0) end
  return layer
end

-- The session's windows, the focused pane's first, and that pane's layer.
local function windows(ctx)
  local view, err = rex.session.view{}
  if view == nil then error(err, 0) end
  for at, window in ipairs(view.windows or {}) do
    for _, layer in ipairs(window.layers or {}) do
      for _, block in ipairs(layer.blocks or {}) do
        if block.block_id == ctx.block_id then
          table.insert(view.windows, 1, table.remove(view.windows, at))
          return view.windows, layer
        end
      end
    end
  end
  error("dffy: the focused pane isn't in a window", 0)
end

-- The pane Toggle floated in `layer`, if it did.
local function floated(layer)
  if layer.kind ~= "floating" then return end
  for _, block in ipairs(layer.blocks or {}) do
    if block.label == LABEL then return block.block_id end
  end
end

local function set_layer(layer, state)
  local _, err = rex.session.set_layer_state{
    layer_id = layer.layer_id, state = state, focus = state == "normal",
  }
  if err ~= nil then error(err, 0) end
end

-- Shows and focuses the pane Toggle floated in `layer` of `window`, moving
-- it to the focused pane's window, `here`.
local function summon(here, window, layer)
  if window == here then return set_layer(layer, "normal") end
  -- Rex floats a pane that's there only from its own window's layout, and
  -- putting it there resizes the programs in the window's other panes. So
  -- it's put beside a new floating pane, which is then closed.
  local made = float(here, { command = { "sleep", "60" }, shell = "none" }, nil, false)
  local _, err = rex.session.move_block{
    block_id = floated(layer), anchor_block_id = made.block_ids[1],
  }
  rex.block(made.block_ids[1]):close()
  if err ~= nil then error(err, 0) end
  set_layer(made, "normal")
end

-- The ids of the viewers running in the repository at `root`, by process.
local function viewers(root)
  local out = ctl(root, { "views", "--json" })
  local ids = {}
  for _, view in ipairs(out and rex.json.decode(out).views or {}) do
    if view.worktree == root then ids[view.pid] = string.format("%d", view.view) end
  end
  return ids
end

-- Runs a dffy ctl command on a viewer of the repository at `root` and
-- shows its pane: the first in the session, from the focused pane's
-- window, else the only one running elsewhere. Returns false when there's
-- neither.
local function drive(ctx, root, args)
  local ids = viewers(root)
  if next(ids) == nil then return false end
  local all = windows(ctx)
  for _, window in ipairs(all) do
    for _, layer in ipairs(window.layers) do
      for _, block in ipairs(layer.blocks or {}) do
        local process = block.creator_name == TERMINAL
          and rex.block.call(TERMINAL, "process", { block_id = block.block_id })
        local id = process and process.foreground and ids[process.foreground.pid]
        if id then
          dffy(root, { "ctl", "--view", id, unpack(args) })
          if floated(layer) == block.block_id then
            summon(all[1], window, layer)
          else
            local _, err = rex.session.focus_block{ block_id = block.block_id }
            if err ~= nil then error(err, 0) end
          end
          return true
        end
      end
    end
  end
  if not ctl(root, { "state" }) then return false end
  dffy(root, { "ctl", unpack(args) })
  return true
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

-- The current branch's review threads, each its first comment, its last
-- and how many replies it has.
local function threads(root)
  local file = rex.json.decode(dffy(root, { "comments", "--json" }))
  local branch = git(root, { "symbolic-ref", "--short", "HEAD" })
  local found, by_id = {}, {}
  for _, c in ipairs(file.comments) do
    if c.in_reply_to then
      local thread = by_id[c.in_reply_to]
      if thread then
        thread.last, thread.replies = c, thread.replies + 1
      end
    -- A thread without a branch shows on every branch.
    elseif c.branch == nil or c.branch == branch then
      by_id[c.id] = { first = c, last = c, replies = 0 }
      found[#found + 1] = by_id[c.id]
    end
  end
  return found, by_id
end

-- A thread as an item to pick, with `detail` at its end.
local function thread_item(thread, detail)
  local c = thread.first
  local title = first_line(c.text)
  local line = c.start and c.start[c.start_side or c.side]
  return {
    id = c.id,
    title = title ~= "" and title or nil,
    subtitle = c.path and line and (c.path .. ":" .. line) or c.path,
    icon = "tag",
    detail = detail,
  }
end

-- Shows a thread in the viewer running in the repository, or in a new one
-- in a split.
local function show_thread(ctx, root, id)
  if drive(ctx, root, { "focus", id }) then return end
  -- The viewer finds only threads on the diff's files, so the branch's
  -- diff when there's a base to compare with.
  local base = default_base(root)
  if base then
    beside(ctx, root, { "diff", "--watch", "--thread", id, "--merge-base", base })
  else
    beside(ctx, root, { "--watch", "--thread", id })
  end
end

-- Changes the comments file by one of dffy comments apply's operations.
local function apply(root, operation)
  dffy(root, { "comments", "apply" }, rex.json.encode({ operation }))
end

function M.setup(opts)
  M.bin = opts.bin

  rex.action{
    category = "Dffy",
    name = "dffy_toggle",
    title = "Dffy: Toggle",
    description = "Show dffy on the repository's uncommitted changes in a floating "
      .. "pane, which follows you between tabs, or minimize it when it has focus.",
    run = function(ctx)
      local all, focused = windows(ctx)
      if floated(focused) then return set_layer(focused, "minimized") end
      local root = repository(ctx)
      for _, window in ipairs(all) do
        for _, layer in ipairs(window.layers) do
          local block_id = floated(layer)
          if block_id and pane_directory(block_id) == root then
            return summon(all[1], window, layer)
          end
        end
      end
      float(all[1], { command = command({ "--watch" }), cwd = root }, LABEL, true)
    end,
  }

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
      if not drive(ctx, root, { "open", "--", path }) then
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
      local items = {}
      for _, thread in ipairs((threads(root))) do
        if #items < MAX_ITEMS then
          items[#items + 1] = thread_item(thread, thread.first.resolved and "resolved" or "open")
        end
      end
      if #items == 0 then error("dffy: no review threads on this branch", 0) end
      local id = rex.ui.pick{
        title = "Go to Thread", placeholder = "Filter threads", items = items,
      }
      if id == nil then return end
      show_thread(ctx, root, id)
    end,
  }

  rex.action{
    category = "Dffy",
    name = "dffy_threads",
    title = "Dffy: Open Threads…",
    description = "Go through the current branch's open review threads: show one, "
      .. "reply to it or resolve it.",
    run = function(ctx)
      local root = repository(ctx)
      local changed = false
      while true do
        local found, by_id = threads(root)
        local items = {}
        for _, thread in ipairs(found) do
          if not thread.first.resolved and #items < MAX_ITEMS then
            local n = thread.replies
            local replies = n == 1 and "1 reply" or n > 1 and n .. " replies" or nil
            items[#items + 1] = thread_item(thread, replies)
          end
        end
        if #items == 0 then
          if changed then return end
          error("dffy: no open review threads on this branch", 0)
        end
        local id = rex.ui.pick{
          title = "Open Threads", placeholder = "Filter threads", items = items,
        }
        if id == nil then return end

        local thread = by_id[id]
        local about = thread_item(thread)
        local author = thread.last.author
        local choice, why = rex.ui.pick{
          title = about.title or about.subtitle,
          placeholder = about.subtitle,
          items = {
            { id = "show", title = "Go to", icon = "code" },
            {
              id = "reply", title = "Reply…", icon = "person",
              subtitle = (author ~= "" and author or "you") .. ": "
                .. first_line(thread.last.text),
            },
            { id = "resolve", title = "Resolve", icon = "tag" },
          },
        }
        if choice == "show" then
          show_thread(ctx, root, id)
          return
        elseif choice == "reply" then
          local text = rex.ui.input{
            title = "Reply", placeholder = about.title, confirm = "Reply",
          }
          if text and trim(text) ~= "" then
            apply(root, { op = "add", comment = { in_reply_to = id, text = text } })
            changed = true
          end
        elseif choice == "resolve" then
          apply(root, { op = "set", id = id, fields = { resolved = true } })
          changed = true
        -- Cancelling goes back to the threads.
        elseif why ~= "cancelled" then
          return
        end
      end
    end,
  }
end

return M
