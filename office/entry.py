"""LibreOffice dispatch service. Only trusted menu commands have handlers."""

import unohelper
from com.sun.star.frame import XDispatch, XDispatchProvider
from com.sun.star.lang import XInitialization

COMMANDS = {
    "insert",
    "edit",
    "delete",
    "refresh",
    "bibliography",
    "style",
    "project",
    "export",
}


class Dispatch(unohelper.Base, XInitialization, XDispatchProvider, XDispatch):
    def __init__(self, ctx):
        self.ctx = ctx
        self.busy = False

    def initialize(self, args):
        self.frame = args[0]

    def queryDispatch(self, url, target, flags):
        if url.Protocol == "vnd.scrinium:" and url.Path in COMMANDS:
            return self
        return None

    def queryDispatches(self, requests):
        return tuple(
            self.queryDispatch(req.FeatureURL, req.FrameName, req.SearchFlags)
            for req in requests
        )

    def addStatusListener(self, listener, url):
        pass

    def removeStatusListener(self, listener, url):
        pass

    def dispatch(self, url, args):
        if self.busy or self.queryDispatch(url, "", 0) is None:
            return
        self.busy = True
        try:
            from scrinium_writer.ui import execute

            execute(self.ctx, self.frame, url.Path)
        finally:
            self.busy = False


g_ImplementationHelper = unohelper.ImplementationHelper()
g_ImplementationHelper.addImplementation(
    Dispatch, "org.scrinium.bib.writer", ("com.sun.star.frame.ProtocolHandler",)
)
