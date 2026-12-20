// Command limiter serves an upstream HTTP service, turning away
// clients that send more than their plan allows.
package main

import (
	"flag"
	"log"
	"net/http"
	"net/http/httputil"
	"net/url"
	"time"

	"github.com/acme/limiter/limit"
	"github.com/acme/limiter/plan"
	"github.com/acme/limiter/server"
	"github.com/acme/limiter/store"
)

func main() {
	plans := flag.String("plans", "plans.json", "the plans, and who is on which")
	w := flag.Duration("window", time.Minute, "how long a window lasts")
	addr := flag.String("addr", ":8080", "where to listen")
	upstream := flag.String("upstream", "http://localhost:3000", "the service")
	flag.Parse()

	target, err := url.Parse(*upstream)
	if err != nil {
		log.Fatal(err)
	}
	book, err := plan.Open(*plans)
	if err != nil {
		log.Fatal(err)
	}
	go book.Follow(time.Minute, nil)

	app := httputil.NewSingleHostReverseProxy(target)
	l := limit.New(*w, store.NewMemory())
	log.Fatal(http.ListenAndServe(*addr, server.Middleware(l, book, app)))
}
