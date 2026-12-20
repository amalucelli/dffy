package server

import (
	"net/http"
	"strconv"

	"github.com/acme/limiter/limit"
	"github.com/acme/limiter/plan"
)

// Middleware turns away requests over the caller's limit with a
// 429, and those with an API key that nobody has with a 401.
func Middleware(l *limit.Limiter, book *plan.Book, next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		who, err := callerOf(r, book)
		if err != nil {
			http.Error(w, err.Error(), http.StatusUnauthorized)
			return
		}
		left, ok := l.Take(who.id, who.limit)
		tellLeft(w.Header(), who.limit, left)
		if !ok {
			wait := l.RetryAfter(who.id)
			w.Header().Set("Retry-After", strconv.Itoa(int(wait.Seconds())))
			http.Error(w, "rate limit exceeded", http.StatusTooManyRequests)
			return
		}
		next.ServeHTTP(w, r)
	})
}

// tellLeft says in an answer's headers how many requests the
// caller's plan allows, and how many of them are left.
func tellLeft(h http.Header, limit, left int) {
	h.Set("RateLimit-Limit", strconv.Itoa(limit))
	h.Set("RateLimit-Remaining", strconv.Itoa(left))
}
