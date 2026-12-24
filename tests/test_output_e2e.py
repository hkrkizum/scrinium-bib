"""Preview and copy the current saved reference, independent of the manuscript."""


def exercise_output(desktop):
    def dark(x, y, width, height):
        return min(desktop.pixels(x, y, width, height)) < 100

    def copied(y, expected):
        # The selected style is loaded asynchronously and may still be pending.
        if not dark(1510, y - 5, 65, 10):
            return False
        desktop.copy("pending")
        desktop.click(1532, y)
        return desktop.clipboard() == expected

    with desktop.start(path=desktop.db):
        desktop.wait("first title", lambda: dark(500, 255, 42, 17))
        desktop.click(540, 265)
        desktop.wait("saved preview", lambda: dark(1222, 287, 46, 12))
        desktop.click(1376, 127)
        desktop.wait("NLM citation", lambda: copied(295, "(1)"))
        desktop.wait("NLM bibliography", lambda: copied(393, "1. alpine."))
        desktop.click(1380, 216)
        desktop.wait("APA option", lambda: dark(1200, 272, 102, 11))
        desktop.click(1265, 277)
        desktop.wait("APA citation", lambda: copied(295, "(Alpine, n.d.)"))
        desktop.click(540, 297)
        desktop.click(540, 265)
        desktop.click(540, 297)
        desktop.wait("last saved reference", lambda: copied(393, "boreal. (n.d.)."))
        # Plain row clicks follow the current tab. Explicit menu actions
        # must open the named tab even when a different one is active.
        desktop.right_click(540, 265)
        desktop.wait("row menu", lambda: dark(554, 277, 54, 12))
        desktop.click(586, 282)
        desktop.wait("metadata tab", lambda: dark(1230, 118, 52, 3))
        desktop.right_click(540, 297)
        desktop.wait("output menu item", lambda: dark(554, 365, 82, 12))
        desktop.click(610, 370)
        desktop.wait("output from menu", lambda: copied(393, "boreal. (n.d.)."))
        desktop.click(1260, 127)
        desktop.wait("back to metadata", lambda: dark(1230, 118, 52, 3))
        print("NLM and APA preview, formatted copy and rapid navigation passed")
