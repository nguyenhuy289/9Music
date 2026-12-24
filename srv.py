import http.server,urllib.parse as u,time
P=b'''<!DOCTYPE html><meta charset=utf-8><meta name=referrer content=strict-origin-when-cross-origin><style>html,body{margin:0;height:100%;background:#000}#p,iframe{width:100%;height:100%;border:0}</style><div id=p></div><script>
const q=new URLSearchParams(location.search),L=o=>fetch('/log?'+new URLSearchParams({n:q.get('n'),...o}));let pl;
function onYouTubeIframeAPIReady(){pl=new YT.Player('p',{videoId:q.get('v'),playerVars:{autoplay:1,playsinline:1,origin:location.origin},events:{onReady(){pl.setVolume(30);pl.playVideo()},onError(e){L({err:e.data})}}})}
setInterval(()=>L({wd:navigator.webdriver,st:pl&&pl.getPlayerState?pl.getPlayerState():'-',t:pl&&pl.getCurrentTime?pl.getCurrentTime().toFixed(1):'-'}),4000)</script><script src=https://www.youtube.com/iframe_api></script>'''
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a):pass
    def do_GET(s):
        if s.path.startswith('/log'): print(time.strftime('%H:%M:%S'),dict(u.parse_qsl(u.urlparse(s.path).query)),flush=True);b=b''
        else: b=P
        s.send_response(200);s.send_header('Content-Type','text/html');s.send_header('Content-Length',str(len(b)));s.end_headers();s.wfile.write(b)
http.server.ThreadingHTTPServer(('127.0.0.1',8123),H).serve_forever()
