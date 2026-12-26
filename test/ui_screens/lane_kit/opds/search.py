"""Supplement the six unchanged opds_download cases with real OpenSearch delivery."""
import opds_download as opds

old_serve, old_steps = opds.serve, opds.steps
opds.CALLS['search'] = ['/opds','/description','/search?q=1','/opds']
def serve(case, calls, epub, monitor, log, port):
    server = old_serve(case, calls, epub, monitor, log, port)
    if case != 'search':
        return server
    def search(self):
        calls.append(self.path)
        if self.path == '/opds':
            link = b'<link rel="search" type="application/opensearchdescription+xml" href="/description"/>'
            return self.reply(200, opds.feed(case).replace(b'<entry>', link+b'<entry>'), 'application/atom+xml')
        if self.path == '/description':
            return self.reply(200, b'<OpenSearchDescription><Url type="application/atom+xml" template="/search?q={searchTerms}"/></OpenSearchDescription>', 'application/opensearchdescription+xml')
        if self.path == '/search?q=1':
            return self.reply(200, opds.feed(case).replace(b'<title>Oracle',b'<title>Search hit'), 'application/atom+xml')
        return self.reply(404)
    server.RequestHandlerClass.do_GET = search
    return server

def steps(case):
    if case != 'search':
        return old_steps(case)
    # Reuse the runner's two count intervals for opening and submitting the keyboard.
    return old_steps('book').split('mark:before-details')[0]+'''mark:before-details
wait-quiet:1
press:left
wait-log:Entering activity: KeyboardEntry
wait-quiet:2
shot:keyboard
mark:after-details
heap:keyboard
mark:before-downloaded
press:confirm
press:down
press:down
press:down
press:down
press:right
press:right
press:confirm
wait-log:wolfSSL GET: .*/search
wait-log:OpdsBookBrowser bands=
wait-quiet:2
shot:search-hit
mark:after-downloaded
heap:search-hit
wait-quiet:2
heap:warm
press:back
wait-log:wolfSSL GET: .*/opds
wait-log:OpdsBookBrowser bands=
wait-quiet:2
heap:back
'''
opds.steps,opds.serve=steps,serve
