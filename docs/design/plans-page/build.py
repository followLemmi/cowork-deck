import re
W='../../../src/next/'
t=re.sub(r'@font-face\s*{[^}]*}','',open(W+'tokens.css').read())
css=t+open(W+'next.css').read()+open('base.css').read()+open('plans.css').read()
css=re.sub(r'([\d.]+)[sdl]?vh\b',lambda m:str(round(float(m[1])*7.2))+'px',css)
html='<!doctype html><html lang="en" data-theme="dark"><head><meta charset="utf-8"><title>Plans prototype</title><style>'+css+'</style></head><body><div id="proto"></div><script>'+open('plans.js').read()+'</script></body></html>'
open('plans-prototype.html','w').write(html); print(len(html))
