// Command limiter serves an upstream HTTP service, turning away
// clients that send more than their limit.
package main

import (
	"flag"
	"log"
	"net/http"
	"net/http/httputil"
	"net/url"
	"time"

	"github.com/acme/limiter/limit"
	"github.com/acme/limiter/report"
	"github.com/acme/limiter/server"
	"github.com/acme/limiter/store"
)

func main() {
	n := flag.Int("limit", 100, "requests a client may make in a window")
	w := flag.Duration("window", time.Minute, "how long a window lasts")
	addr := flag.String("addr", ":8080", "where to listen")
	upstream := flag.String("upstream", "http://localhost:3000", "the service")
	every := flag.Duration("report", time.Minute, "how often to send usage")
	flag.Parse()

	target, err := url.Parse(*upstream)
	if err != nil {
		log.Fatal(err)
	}
	app := httputil.NewSingleHostReverseProxy(target)
	counts := store.NewMemory()
	go counts.Sweep(time.Minute, nil)
	l := limit.New(*n, *w, counts)
	rep := report.New(*every)
	h := server.Middleware(l, rep, app)
	log.Fatal(http.ListenAndServe(*addr, h))
}
