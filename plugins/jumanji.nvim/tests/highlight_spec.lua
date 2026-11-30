local h = require("helpers")

-- A colorscheme whose every standard group has a colour of its own, with
-- Comment italic as in many themes.
local scheme = [[
	vim.cmd("highlight clear")
	local groups = { "Comment", "NonText", "Special", "Constant", "Number", "Identifier", "String",
		"Character", "Function", "Title", "Type", "Statement", "Operator", "Directory" }
	for i, name in ipairs(groups) do
		vim.api.nvim_set_hl(0, name, { fg = i * 0x0a0b0c, italic = name == "Comment" })
	end
	vim.api.nvim_exec_autocmds("ColorScheme", {})
]]

local commit_row = [[
	local out = {}
	for _, name in ipairs({ "JumanjiGraph", "JumanjiChangeIdPrefix", "JumanjiWorkspace", "JumanjiBookmark",
		"JumanjiAuthor", "JumanjiTimestamp", "JumanjiCommitId" }) do
		local hl = vim.api.nvim_get_hl(0, { name = name, link = false })
		out[name] = { fg = hl.fg, italic = hl.italic or false }
	end
	return out
]]

h.test("each part of a commit row has a colour of its own, none italic", function()
	local nvim = h.nvim(h.repo().main)
	h.lua(nvim, scheme)

	local parts = h.lua(nvim, commit_row)

	local by_fg = {}
	for name, hl in pairs(parts) do
		h.truthy(hl.fg, name .. " has no colour")
		h.eq(false, hl.italic, name .. " is italic")
		h.eq(nil, by_fg[hl.fg], name .. " has the colour of " .. tostring(by_fg[hl.fg]))
		by_fg[hl.fg] = name
	end
end)
