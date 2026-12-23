#!/usr/bin/env bash
# A Chromium for the tests: it answers what the deck asks of one, over the same pipes,
# and writes down what it was asked in `asked.log`, beside the browsers' directory.
for a in "$@"; do case "$a" in --user-data-dir=*) profile=${a#*=}; log=${profile%/*/*/*}/asked.log; echo "profile $profile" >> "$log" ;; esac; done
say() { printf '%s\0' "$1" >&4; }
n=0
while IFS= read -r -d '' m <&3; do
  id=${m#*\"id\":}; id=${id%%[,\}]*}
  method=${m#*\"method\":\"}; method=${method%%\"*}
  session=; case "$m" in *\"sessionId\":\"*) session=${m##*\"sessionId\":\"}; session=${session%%\"*} ;; esac
  from=; [ -n "$session" ] && from=",\"sessionId\":\"$session\""
  r='{}'; after=
  case "$method" in
    Target.createTarget) n=$((n + 1)); r="{\"targetId\":\"T$n\"}" ;;
    Target.attachToTarget) t=${m#*\"targetId\":\"}; r="{\"sessionId\":\"S${t%%\"*}\"}" ;;
    Target.getTargetInfo) t=${m#*\"targetId\":\"}; t=${t%%\"*}; r="{\"targetInfo\":{\"targetId\":\"$t\",\"type\":\"page\",\"url\":\"http://localhost:3000/\",\"title\":\"Shop\"}}" ;;
    Browser.getWindowForTarget) r='{"windowId":1,"bounds":{"width":1300,"height":900}}' ;;
    Page.getNavigationHistory) r='{"currentIndex":1,"entries":[{"id":1,"url":"about:blank"},{"id":2,"url":"http://localhost:3000/","title":"Shop"}]}' ;;
    Page.navigate)
      case "$m" in
        *cowork-deck.invalid*) after="{\"method\":\"Fetch.requestPaused\",\"params\":{\"requestId\":\"r\",\"request\":{\"url\":\"https://cowork-deck.invalid/\"}}$from}" ;;
        *popup*) after="{\"method\":\"Target.targetCreated\",\"params\":{\"targetInfo\":{\"targetId\":\"P1\",\"type\":\"page\",\"url\":\"http://localhost:3000/new\",\"openerId\":\"T1\"}}}" ;;
      esac ;;
    Fetch.fulfillRequest) after="{\"method\":\"Page.loadEventFired\",\"params\":{}$from}" ;;
    Storage.getCookies) r='{"cookies":[{"name":"kept","value":"1","session":false,"size":5,"expires":9},{"name":"signed","value":"in","session":true,"size":8,"expires":-1}]}' ;;
    Runtime.evaluate)
      case "$m" in
        *'"grant('*) after="{\"method\":\"Runtime.bindingCalled\",\"params\":{\"name\":\"deckEncoder\",\"payload\":\"{\\\"data\\\":\\\"cGljdHVyZQ==\\\",\\\"key\\\":true,\\\"w\\\":1280,\\\"h\\\":800}\"}$from}" ;;
        *innerWidth*) r='{"result":{"value":[1280,800]}}' ;;
        *) r='{"result":{"value":"Shop"}}' ;;
      esac ;;
    Browser.close) say "{\"id\":$id,\"result\":{}}"; echo "$method" >> "$log"; exit 0 ;;
  esac
  case "$method" in Input.*|Storage.setCookies|Target.closeTarget|DOM.setFileInputFiles) echo "$m" >> "$log" ;; Target.createTarget) echo "$m" >> "$log" ;; esac
  say "{\"id\":$id,\"result\":$r$from}"
  [ -n "$after" ] && say "$after"
done
exit 0
