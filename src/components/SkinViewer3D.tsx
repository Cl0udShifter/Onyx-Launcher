import { useEffect, useRef, useState } from "react";
import { IdleAnimation, SkinViewer, WalkingAnimation } from "skinview3d";
import type { SkinVariant } from "../lib/bindings";
import { toImageDataUri } from "../lib/format";

export type SkinAnimationMode = "idle" | "walk" | "none";

interface SkinViewer3DProps {
  skinTextureBase64: string | null;
  capeTextureBase64: string | null;
  variant: SkinVariant;
  animation: SkinAnimationMode;
  showOuterLayer: boolean;
  resetSignal: number;
}

export function SkinViewer3D({
  skinTextureBase64,
  capeTextureBase64,
  variant,
  animation,
  showOuterLayer,
  resetSignal,
}: SkinViewer3DProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewerRef = useRef<SkinViewer | null>(null);
  const [webglError, setWebglError] = useState(false);

  // Initialize SkinViewer once
  useEffect(() => {
    const canvas = canvasRef.current;
    const container = containerRef.current;
    if (!canvas || !container) return;

    let viewer: SkinViewer;
    try {
      const rect = container.getBoundingClientRect();
      viewer = new SkinViewer({
        canvas,
        width: Math.max(240, Math.floor(rect.width)),
        height: Math.max(320, Math.floor(rect.height)),
      });
    } catch {
      setWebglError(true);
      return;
    }

    viewer.fov = 50;
    viewer.zoom = 0.86;
    viewer.autoRotate = false;
    viewer.controls.enableRotate = true;
    viewer.controls.enableZoom = true;
    viewer.controls.enablePan = false;
    viewer.globalLight.intensity = 2.4;
    viewer.cameraLight.intensity = 1.2;
    viewer.playerObject.rotation.y = -0.35;
    viewerRef.current = viewer;

    const ro = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry || !viewerRef.current) return;
      const w = Math.max(220, Math.floor(entry.contentRect.width));
      const h = Math.max(300, Math.floor(entry.contentRect.height));
      viewerRef.current.setSize(w, h);
    });
    ro.observe(container);

    return () => {
      ro.disconnect();
      viewer.dispose();
      viewerRef.current = null;
    };
  }, []);

  // Load skin texture & variant
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer) return;
    const uri = toImageDataUri(skinTextureBase64);
    if (!uri) {
      viewer.resetSkin();
      return;
    }
    const model = variant === "slim" ? "slim" : "default";
    viewer.loadSkin(uri, { model }).catch(() => {});
  }, [skinTextureBase64, variant]);

  // Load or reset cape texture
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer) return;
    const uri = toImageDataUri(capeTextureBase64);
    if (!uri) {
      viewer.resetCape();
      return;
    }
    viewer.loadCape(uri).catch(() => {});
  }, [capeTextureBase64]);

  // Animation mode
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer) return;
    if (animation === "idle") {
      const anim = new IdleAnimation();
      anim.speed = 0.7;
      viewer.animation = anim;
    } else if (animation === "walk") {
      const anim = new WalkingAnimation();
      anim.speed = 0.65;
      viewer.animation = anim;
    } else {
      viewer.animation = null;
    }
  }, [animation]);

  // Outer 3D layer visibility
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer) return;
    const skin = viewer.playerObject.skin;
    skin.head.outerLayer.visible = showOuterLayer;
    skin.body.outerLayer.visible = showOuterLayer;
    skin.leftArm.outerLayer.visible = showOuterLayer;
    skin.rightArm.outerLayer.visible = showOuterLayer;
    skin.leftLeg.outerLayer.visible = showOuterLayer;
    skin.rightLeg.outerLayer.visible = showOuterLayer;
  }, [showOuterLayer, skinTextureBase64]);

  // Reset camera angle
  useEffect(() => {
    if (resetSignal === 0) return;
    const viewer = viewerRef.current;
    if (!viewer) return;
    viewer.resetCameraPose();
    viewer.zoom = 0.86;
    viewer.playerObject.rotation.y = -0.35;
  }, [resetSignal]);

  if (webglError) {
    return (
      <div className="flex h-full min-h-[340px] flex-col items-center justify-center rounded-xl border border-onyx-border bg-onyx-canvas/70 p-6 text-center text-xs text-onyx-muted">
        Visualizador 3D indisponivel neste ambiente WebGL.
      </div>
    );
  }

  return (
    <div
      ref={containerRef}
      className="relative h-full min-h-[340px] w-full select-none overflow-hidden"
    >
      <canvas
        ref={canvasRef}
        aria-label="Visualizador 3D da skin"
        className="block h-full w-full cursor-grab active:cursor-grabbing"
      />
      <div className="pointer-events-none absolute bottom-2.5 left-1/2 -translate-x-1/2 rounded-md border border-onyx-border/80 bg-onyx-dock/85 px-2.5 py-1 text-[10px] text-onyx-muted">
        Arraste para girar · Scroll para zoom
      </div>
    </div>
  );
}
