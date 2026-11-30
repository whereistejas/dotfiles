if vim.g.loaded_jumanji then return end
vim.g.loaded_jumanji = true

-- Normal's text a fifth of the way into its background, or Comment's colour
-- under a theme that leaves Normal's colours to the terminal.
local function faded()
	local normal = vim.api.nvim_get_hl(0, { name = "Normal", link = false })
	if not (normal.fg and normal.bg) then return vim.api.nvim_get_hl(0, { name = "Comment", link = false }).fg end

	local out = 0
	for shift = 0, 16, 8 do
		local fg = bit.band(bit.rshift(normal.fg, shift), 0xff)
		local bg = bit.band(bit.rshift(normal.bg, shift), 0xff)
		out = out + bit.lshift(math.floor(fg + (bg - fg) / 5 + 0.5), shift)
	end
	return out
end

-- A group to link to, or one to take only the colour of: the parts of a
-- commit row drop the italics many themes give Comment.
local function set_highlights()
	for name, spec in pairs({
		JumanjiGraph = { fg = "NonText" },
		JumanjiWorkingCopy = "Title",
		JumanjiChangeIdPrefix = { fg = "Special", bold = true },
		JumanjiChangeId = { fg = "Comment" },
		JumanjiCommitId = { fg = "Function" },
		JumanjiBookmark = { fg = "Constant", bold = true },
		JumanjiMergeRequest = "Number",
		JumanjiWorkspace = "Title",
		JumanjiConflict = "DiagnosticError",
		JumanjiDim = "Comment",
		JumanjiAuthor = { fg = "String" },
		JumanjiTimestamp = { fg = "Comment" },
		JumanjiFileAdded = "Added",
		JumanjiFileModified = "Changed",
		JumanjiFileDeleted = "Removed",
		JumanjiSelected = "Special",
		JumanjiCursorBlock = "CursorLine",
		JumanjiStale = "DiagnosticWarn",
	}) do
		if type(spec) == "string" then
			vim.api.nvim_set_hl(0, name, { link = spec, default = true })
		else
			local from = vim.api.nvim_get_hl(0, { name = spec.fg, link = false })
			vim.api.nvim_set_hl(0, name, { fg = from.fg, ctermfg = from.ctermfg, bold = spec.bold, default = true })
		end
	end
	vim.api.nvim_set_hl(0, "JumanjiDetail", { fg = faded(), default = true })
end

set_highlights()
vim.api.nvim_create_autocmd("ColorScheme", {
	group = vim.api.nvim_create_augroup("jumanji-highlights", { clear = true }),
	callback = set_highlights,
})

local read_group = vim.api.nvim_create_augroup("jumanji-read", { clear = true })
vim.api.nvim_create_autocmd("BufReadCmd", {
	group = read_group,
	pattern = "jumanji:///*",
	callback = function(args) require("jumanji.diff").read(args.buf) end,
})
vim.api.nvim_create_autocmd("BufWinEnter", {
	group = read_group,
	pattern = "jumanji:///*",
	callback = function(args) require("jumanji.diff").on_win_enter(args.buf) end,
})
vim.api.nvim_create_autocmd("BufReadCmd", {
	group = read_group,
	pattern = "jumanji://show/*",
	callback = function(args) require("jumanji.diff").read_show(args.buf) end,
})
vim.api.nvim_create_autocmd("BufReadCmd", {
	group = read_group,
	pattern = "jumanji://log/*",
	callback = function(args) require("jumanji").read(args.buf) end,
})

local has_snacks, snacks_sources = pcall(require, "snacks.picker.config.sources")
if has_snacks then require("jumanji.picker").register(snacks_sources) end

vim.api.nvim_create_user_command("J", function(opts)
	require("jumanji.cmd").run(opts.args)
end, {
	nargs = "*",
	complete = function(...) return require("jumanji.cmd").complete(...) end,
	desc = "Run jj; no args or `log [-r REVSET]` opens the log view",
})
