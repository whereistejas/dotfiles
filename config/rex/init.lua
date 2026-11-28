local function send_csi(seq)
  return function()
    rex.block.call("com.superlogical.terminal", "write", { data = "\27[" .. seq })
    return true
  end
end

rex.bind("cmd+h", send_csi("104;9u"))
rex.bind("cmd+j", send_csi("106;9u"))
rex.bind("cmd+l", send_csi("108;9u"))
rex.bind("shift+cmd+h", send_csi("104;10u"))
rex.bind("shift+cmd+j", send_csi("106;10u"))
rex.bind("shift+cmd+k", send_csi("107;10u"))
rex.bind("shift+cmd+l", send_csi("108;10u"))
rex.bind("cmd+[", "client.tab.previous")
rex.bind("cmd+]", "client.tab.next")
rex.bind("cmd+t", "client.tab.new")
rex.bind("ctrl+tab", "client.tab.next")

rex.set("resume.trust.pi_plain", { command = { "pi", "--session", rex.match.uuid } })
