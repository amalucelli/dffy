package server

import (
	"errors"
	"net"
	"net/http"

	"github.com/acme/limiter/plan"
)

var errUnknownKey = errors.New("unknown API key; leave it out for the free plan")

// caller is who a request counts against, and how many
// they may make in a window.
type caller struct {
	id    string
	limit int
}

// callerOf is the customer whose API key the request has.
// Without a key it's the address it came from, on the free
// plan. A key that nobody has is an error, so that a typo
// never passes for a free request.
func callerOf(r *http.Request, book *plan.Book) (caller, error) {
	key := r.Header.Get("X-Api-Key")
	if key == "" {
		return caller{address(r), book.Free().Limit}, nil
	}
	who, p, ok := book.Find(key)
	if !ok {
		return caller{}, errUnknownKey
	}
	return caller{"customer " + who.Name, p.Limit}, nil
}

// address is where the request came from, without its port.
func address(r *http.Request) string {
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		return r.RemoteAddr
	}
	return host
}
