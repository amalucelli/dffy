package server

import (
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/acme/limiter/limit"
	"github.com/acme/limiter/report"
	"github.com/acme/limiter/store"
)

func TestRetryAfterRoundsUp(t *testing.T) {
	l := limit.New(1, time.Minute, store.NewMemory())
	at := time.Date(2026, 1, 1, 12, 0, 59, 600e6, time.UTC)
	l.Now = func() time.Time { return at }
	ok := http.HandlerFunc(func(http.ResponseWriter, *http.Request) {})
	h := Middleware(l, report.New(time.Hour), ok)

	var w *httptest.ResponseRecorder
	for _, want := range []int{http.StatusOK, http.StatusTooManyRequests} {
		w = httptest.NewRecorder()
		h.ServeHTTP(w, httptest.NewRequest("GET", "/", nil))
		if w.Code != want {
			t.Fatalf("got %d, want %d", w.Code, want)
		}
	}
	// 400ms are left in the window: a client told 0 comes straight back.
	if got := w.Header().Get("Retry-After"); got != "1" {
		t.Fatalf("Retry-After is %q with 400ms left, want 1", got)
	}
}
