package server

import (
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/acme/limiter/limit"
	"github.com/acme/limiter/plan"
	"github.com/acme/limiter/store"
)

const plans = `{
	"plans": {"free": {"limit": 1}, "team": {"limit": 3}},
	"customers": {"key-1": {"name": "Acme", "plan": "team"}}
}`

func handler(t *testing.T) http.Handler {
	t.Helper()
	path := filepath.Join(t.TempDir(), "plans.json")
	if err := os.WriteFile(path, []byte(plans), 0o600); err != nil {
		t.Fatal(err)
	}
	book, err := plan.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	ok := http.HandlerFunc(func(http.ResponseWriter, *http.Request) {})
	return Middleware(limit.New(time.Hour, store.NewMemory()), book, ok)
}

func get(h http.Handler, key, from string) *httptest.ResponseRecorder {
	r := httptest.NewRequest("GET", "/", nil)
	r.RemoteAddr = from
	if key != "" {
		r.Header.Set("X-Api-Key", key)
	}
	w := httptest.NewRecorder()
	h.ServeHTTP(w, r)
	return w
}

func TestACustomersMachinesShareOneLimit(t *testing.T) {
	h := handler(t)
	for i, want := range []string{"2", "1", "0"} {
		from := []string{"10.0.0.1:1", "10.0.0.2:1", "10.0.0.3:1"}[i]
		w := get(h, "key-1", from)
		if got := w.Header().Get("RateLimit-Remaining"); got != want {
			t.Fatalf("request %d says %s left, want %s", i+1, got, want)
		}
	}
	if w := get(h, "key-1", "10.0.0.4:1"); w.Code != http.StatusTooManyRequests {
		t.Fatalf("the fourth request got %d", w.Code)
	}
}

func TestAnUnknownKeyIsTurnedAway(t *testing.T) {
	if w := get(handler(t), "key-2", "10.0.0.1:1"); w.Code != http.StatusUnauthorized {
		t.Fatalf("got %d", w.Code)
	}
}
