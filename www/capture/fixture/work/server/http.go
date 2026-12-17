package server

import (
	"net"
	"net/http"
	"strconv"
	"strings"

	"github.com/acme/limiter/limit"
	"github.com/acme/limiter/report"
)

// Middleware turns away requests over the limit with a 429, and tells
// the reporter about every request it lets through. Every answer says
// what the limit is, as the RateLimit headers draft has it.
func Middleware(l *limit.Limiter, rep *report.Reporter, next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		key := clientKey(r)
		w.Header().Set("RateLimit-Limit", strconv.Itoa(l.Limit))
		if !l.Allow(key) {
			wait := l.RetryAfter(key)
			secs := int(wait.Seconds())
			w.Header().Set("Retry-After", strconv.Itoa(secs))
			w.Header().Set("RateLimit-Reset", strconv.Itoa(secs))
			http.Error(w, "rate limit exceeded", http.StatusTooManyRequests)
			return
		}
		rep.Record(key)
		next.ServeHTTP(w, r)
	})
}

// clientKey is the client a proxy forwarded the request for, else the
// address it came from, without its port.
func clientKey(r *http.Request) string {
	if fwd := r.Header.Get("X-Forwarded-For"); fwd != "" {
		first, _, _ := strings.Cut(fwd, ",")
		return strings.TrimSpace(first)
	}
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		return r.RemoteAddr
	}
	return host
}
