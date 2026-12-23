import re
W='../../../src/next/'
t=open(W+'tokens.css').read().replace('./fonts/',W+'fonts/')
html='<!doctype html><html lang="en" data-theme="dark"><head><meta charset="utf-8"><title>Work page prototype</title><style>'+t+open(W+'next.css').read()+open('proto.css').read()+'</style></head><body><div id="proto"></div><script>'+open('proto.js').read()+'</script></body></html>'
open('work-prototype.html','w').write(html); print(len(html))
