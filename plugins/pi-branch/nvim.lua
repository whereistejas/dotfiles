local M = {}

-- The window showing the terminal that runs pi: its job pid is one of pi's ancestors.
local function pi_window(pids)
  local wanted = {}
  for _, pid in ipairs(pids) do
    wanted[pid] = true
  end
  local wins = vim.list_extend(vim.api.nvim_tabpage_list_wins(0), vim.api.nvim_list_wins())
  for _, win in ipairs(wins) do
    local buf = vim.api.nvim_win_get_buf(win)
    if vim.bo[buf].buftype == "terminal" then
      local ok, pid = pcall(vim.fn.jobpid, vim.bo[buf].channel)
      if ok and wanted[pid] then
        return win, buf
      end
    end
  end
end

local function show(buf, pids)
  local win, own = pi_window(pids)
  if own then
    vim.bo[own].bufhidden = "hide"
  end
  vim.api.nvim_win_set_buf(win or 0, buf)
  return own
end

-- The text area of the window showing pi, else of the current window. A terminal
-- started under nvim_buf_call gets the 5-row autocmd window's size otherwise, and
-- pi's TUI fully redraws its whole history on every frame at that height.
local function pi_size(pids)
  local win = pi_window(pids) or vim.api.nvim_get_current_win()
  local info = vim.fn.getwininfo(win)[1]
  return info.width - info.textoff, info.height
end

function M.open(a)
  local width, height = pi_size(a.pids)
  local buf = vim.api.nvim_create_buf(true, false)
  vim.bo[buf].bufhidden = "hide"
  vim.api.nvim_buf_call(buf, function()
    vim.fn.jobstart(a.cmd, {
      term = true,
      cwd = a.cwd,
      width = width,
      height = height,
      on_exit = a.exit_file and function(_, code)
        -- Closing a branch deletes its folder after wiping this buffer, so the job can exit after it's gone.
        if vim.fn.isdirectory(vim.fs.dirname(a.exit_file)) == 0 then
          return
        end
        local tail = vim.api.nvim_buf_is_valid(buf) and vim.api.nvim_buf_get_lines(buf, -60, -1, false) or {}
        vim.fn.writefile({ vim.json.encode({ code = code, tail = tail }) }, a.exit_file)
      end,
    })
  end)
  vim.b[buf].pi_branch = a.name
  vim.b[buf].pi_orc = a.orc
  local own = a.show and show(buf, a.pids) or select(2, pi_window(a.pids))
  return { buf = buf, own = own }
end

function M.show(a)
  if not vim.api.nvim_buf_is_valid(a.buf) then
    return { error = "its terminal buffer is gone" }
  end
  show(a.buf, a.pids)
  return {}
end

-- The terminal the branch started in, or one its pi was restored into after nvim
-- restarted. A restart reuses buffer numbers, so a.buf alone may be another buffer.
local function runs_branch(buf, a)
  if vim.bo[buf].buftype ~= "terminal" then
    return false
  end
  if buf == a.buf and vim.b[buf].pi_branch == a.name then
    return true
  end
  local session = vim.b[buf].pi_session
  return type(session) == "table" and session.file == a.file
end

-- The terminal running the branch's session: the one whose job is its pi or an
-- ancestor of it, else one started with `--session <file>` or restored with it.
local function session_terminal(a)
  local jobs, by_file = {}, nil
  for _, buf in ipairs(vim.api.nvim_list_bufs()) do
    if vim.bo[buf].buftype == "terminal" then
      local ok, pid = pcall(vim.fn.jobpid, vim.bo[buf].channel)
      if ok then
        jobs[pid] = buf
      end
      local session = vim.b[buf].pi_session
      local arg = vim.api.nvim_buf_get_name(buf):match("^term://.-//%d+:.-%-%-session%s+(%S+)")
      if not by_file and ((type(session) == "table" and session.file == a.file) or arg == a.file) then
        by_file = buf
      end
    end
  end

  local pid = a.pid
  for _ = 1, 16 do
    if not pid or pid <= 1 then
      break
    end
    if jobs[pid] then
      return jobs[pid]
    end
    local proc = vim.api.nvim_get_proc(pid)
    pid = proc and proc.ppid
  end
  return by_file
end

-- The recorded buffer while it still carries the branch's name, else the
-- terminal running its session, tagged with the branch and its Orc. Adopted
-- branches record the buffer they had under their old Orc, maybe in another nvim.
function M.locate(a)
  local buf = a.buf
  if not (buf and vim.api.nvim_buf_is_valid(buf) and vim.b[buf].pi_branch == a.name) then
    buf = session_terminal(a)
  end
  if buf then
    vim.b[buf].pi_branch = a.name
    vim.b[buf].pi_orc = a.orc
  end
  return { buf = buf }
end

function M.close(a)
  for _, buf in ipairs(vim.api.nvim_list_bufs()) do
    if runs_branch(buf, a) then
      vim.api.nvim_buf_delete(buf, { force = true })
    end
  end
  return {}
end

return M
