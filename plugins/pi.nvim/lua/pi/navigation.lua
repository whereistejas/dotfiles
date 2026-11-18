local M = {}

local function is_code(win)
	return vim.api.nvim_win_get_config(win).relative == ""
		and vim.bo[vim.api.nvim_win_get_buf(win)].buftype == ""
end

-- The previous window if it shows code, else the first in the tab that does,
-- else a new split beside the terminal.
function M.code_window()
	local previous = vim.fn.win_getid(vim.fn.winnr("#"))
	if previous ~= 0 and is_code(previous) then return previous end

	for _, win in ipairs(vim.api.nvim_tabpage_list_wins(0)) do
		if is_code(win) then return win end
	end
	vim.cmd("leftabove vsplit")
	return vim.api.nvim_get_current_win()
end

---@param with_line boolean
function M.file(with_line)
	local cwd = require("pi").cwd()
	if not cwd then return end

	local filename = vim.fn.expand("<cfile>")
	if filename == "" then return end

	local line
	if with_line then
		local text = vim.api.nvim_get_current_line()
		local col = vim.api.nvim_win_get_cursor(0)[2] + 1
		local start, stop = text:find(filename, 1, true)
		while start and stop < col do
			start, stop = text:find(filename, stop + 1, true)
		end
		line = stop and tonumber(text:sub(stop + 1):match("^:(%d+)"))
	end

	local path = vim.fs.normalize(filename)
	if path:sub(1, 1) ~= "/" then
		path = vim.fs.normalize(vim.fs.joinpath(cwd, path))
	end
	if vim.fn.filereadable(path) == 0 then
		vim.notify("pi: no file " .. path, vim.log.levels.WARN)
		return
	end

	vim.api.nvim_set_current_win(M.code_window())
	vim.cmd.edit(vim.fn.fnameescape(path))
	if line then
		vim.api.nvim_win_set_cursor(0, {
			math.max(1, math.min(line, vim.api.nvim_buf_line_count(0))), 0,
		})
	end
end

---@param buf integer
function M.attach(buf)
	if not require("pi").cwd(buf) then return end

	vim.keymap.set("n", "gd", function() require("pi.definition").jump() end, {
		buffer = buf,
		desc = "Go to the definition of the symbol under the cursor",
	})
	vim.keymap.set("n", "gf", function() M.file(false) end, {
		buffer = buf,
		desc = "Open the file under the cursor",
	})
	vim.keymap.set("n", "gF", function() M.file(true) end, {
		buffer = buf,
		desc = "Open the file and line under the cursor",
	})
end

return M
