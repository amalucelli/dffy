package limit

import (
	"testing"
	"time"

	"github.com/acme/limiter/store"
)

func fixedClock(t time.Time) func() time.Time {
	return func() time.Time { return t }
}

func TestAllowUpToLimit(t *testing.T) {
	l := New(3, time.Minute, store.NewMemory())
	l.Now = fixedClock(time.Date(2026, 1, 1, 12, 0, 30, 0, time.UTC))
	for i := 0; i < 3; i++ {
		if !l.Allow("a") {
			t.Fatalf("request %d was turned away", i+1)
		}
	}
	if l.Allow("a") {
		t.Fatal("the fourth request was allowed")
	}
}

func TestBurstResets(t *testing.T) {
	l := New(1, time.Minute, store.NewMemory())
	l.Now = fixedClock(time.Date(2026, 1, 1, 12, 0, 59, 0, time.UTC))
	l.Allow("a")
	l.Now = fixedClock(time.Date(2026, 1, 1, 12, 1, 0, 0, time.UTC))
	if !l.Allow("a") {
		t.Fatal("a new window still counted the old one")
	}
}

func TestKeysAreSeparate(t *testing.T) {
	l := New(1, time.Minute, store.NewMemory())
	l.Allow("a")
	if !l.Allow("b") {
		t.Fatal("b was limited by a's requests")
	}
}
