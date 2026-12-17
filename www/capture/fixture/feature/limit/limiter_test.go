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

func TestSlidingWindowCountsTheOneBefore(t *testing.T) {
	l := New(4, time.Minute, store.NewMemory())
	l.Now = fixedClock(time.Date(2026, 1, 1, 12, 0, 50, 0, time.UTC))
	for i := 0; i < 4; i++ {
		l.Allow("a")
	}
	l.Now = fixedClock(time.Date(2026, 1, 1, 12, 1, 15, 0, time.UTC))
	if l.Allow("a") {
		t.Fatal("three of the last minute's four still overlap")
	}
}

func TestKeysAreSeparate(t *testing.T) {
	l := New(1, time.Minute, store.NewMemory())
	l.Allow("a")
	if !l.Allow("b") {
		t.Fatal("b was limited by a's requests")
	}
}
