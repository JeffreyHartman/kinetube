' kinetube TV Player: plays the Stream URLs kinetube sends over ECP.
' kinetube holds the Queue; this app plays one Video at a time and stays
' open on a black screen when it ends. Back exits.
'
' Start:  POST :8060/launch/dev?url=<url>&start=<seconds>
' Then:   POST :8060/input?cmd=load&url=<url>&start=<seconds>
'         POST :8060/input?cmd=pause | cmd=resume | cmd=stop
'         POST :8060/input?cmd=seek&by=<seconds, may be negative>
sub Main(args as Dynamic)
    screen = CreateObject("roSGScreen")
    port = CreateObject("roMessagePort")
    screen.setMessagePort(port)
    scene = screen.CreateScene("PlayerScene")
    screen.show()

    input = CreateObject("roInput")
    input.setMessagePort(port)

    if args.url <> invalid then scene.command = { cmd: "load", url: args.url, start: args.start }

    while true
        msg = wait(0, port)
        t = type(msg)
        if t = "roSGScreenEvent" and msg.isScreenClosed() then return
        if t = "roInputEvent" then
            info = msg.getInfo()
            cmd = info.cmd
            if cmd = invalid and info.url <> invalid then cmd = "load"
            if cmd <> invalid then
                scene.command = { cmd: cmd, url: info.url, start: info.start, by: info.by }
            end if
        end if
    end while
end sub
