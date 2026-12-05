' kinetube Player: plays the Stream URL it gets from kinetube over ECP.
' Launch: POST :8060/launch/dev?url=<url>   While running: POST :8060/input?url=<url>
sub Main(args as Dynamic)
    screen = CreateObject("roSGScreen")
    port = CreateObject("roMessagePort")
    screen.setMessagePort(port)
    scene = screen.CreateScene("PlayerScene")
    screen.show()

    input = CreateObject("roInput")
    input.setMessagePort(port)

    if args.url <> invalid then scene.url = args.url

    while true
        msg = wait(0, port)
        t = type(msg)
        if t = "roSGScreenEvent" and msg.isScreenClosed() then return
        if t = "roInputEvent" then
            info = msg.getInfo()
            if info.url <> invalid then scene.url = info.url
        end if
    end while
end sub
