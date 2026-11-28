package dev.bamboo.legacy;

import static org.objectweb.asm.Opcodes.*;

import dev.bamboo.atlas.AtlasAgent;
import java.io.IOException;
import java.nio.file.Path;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.IincInsnNode;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TypeInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Applies the shared upload policy to the recognized vanilla chunk renderers. */
final class LegacyAtlasPatch {
    private static final String RUNTIME = "dev/bamboo/legacy/LegacyAtlas";
    private static final String ATLAS = "L" + RUNTIME + "$Atlas;";
    private static final String SPRITE = "L" + RUNTIME + "$Sprite;";
    private static final String INTERPOLATED_SPRITE = "L" + RUNTIME + "$InterpolatedSprite;";
    private static final String INTERPOLATION_INPUTS = "D[[I[[I";
    private static final String STATE = "L" + RUNTIME + "$SpriteState;";
    private static final String MESH = "L" + RUNTIME + "$Mesh;";
    private static final String USAGE = "L" + RUNTIME + "$Usage;";
    private static final String UPLOAD_ARGUMENTS = "[[IIIIIZZ";
    private static final String UPLOAD = "(" + UPLOAD_ARGUMENTS + ")V";
    private static final String QUAD_SPRITE = "bamboo$atlasSprite";

    static final class AtlasClasses {
        final String map, sprite, animations;
        final String blockType;
        final MethodNode stitch, reload, tick;
        final MethodInsnNode bind, texture, upload, vbosEnabled;
        final List<MethodNode> uv;
        final MethodNode keyframe, interpolation;

        AtlasClasses(String map, String sprite, String animations, MethodNode stitch, MethodNode reload,
                MethodNode tick, MethodInsnNode bind, MethodInsnNode texture, MethodInsnNode upload,
                MethodInsnNode vbosEnabled, List<MethodNode> uv, MethodNode keyframe,
                MethodNode interpolation, String blockType) {
            this.map = map;
            this.sprite = sprite;
            this.animations = animations;
            this.stitch = stitch;
            this.reload = reload;
            this.tick = tick;
            this.bind = bind;
            this.texture = texture;
            this.upload = upload;
            this.vbosEnabled = vbosEnabled;
            this.uv = uv;
            this.keyframe = keyframe;
            this.interpolation = interpolation;
            this.blockType = blockType;
        }
    }

    static final class DisplayListClasses {
        final String chunk, listBase, batches;
        final MethodNode begin, end, rebuild, draw;
        final Map<String, Integer> deletes;

        DisplayListClasses(String chunk, MethodNode begin, MethodNode end, MethodNode rebuild,
                String listBase, String batches, MethodNode draw, Map<String, Integer> deletes) {
            this.chunk = chunk;
            this.begin = begin;
            this.end = end;
            this.rebuild = rebuild;
            this.listBase = listBase;
            this.batches = batches;
            this.draw = draw;
            this.deletes = deletes;
        }
    }

    static final class QuadClasses {
        final String baked, retextured, spriteField, replacementField, faceBakery;
        final MethodNode vertexData, bake;

        QuadClasses(String baked, String retextured, MethodNode vertexData, String spriteField,
                String replacementField, String faceBakery, MethodNode bake) {
            this.baked = baked;
            this.retextured = retextured;
            this.vertexData = vertexData;
            this.spriteField = spriteField;
            this.replacementField = replacementField;
            this.faceBakery = faceBakery;
            this.bake = bake;
        }
    }

    static final class MeshClasses {
        final String chunk, task, compiled, vertexBuffer, dispatcher, vboList, displayList;
        final MethodNode draw, rebuild, compiledResult, queueUpload;
        final MethodInsnNode drawBuffer, upload, vbosEnabled;

        MeshClasses(String chunk, String task, String compiled, String vertexBuffer, String dispatcher,
                String vboList, String displayList, MethodNode draw, MethodInsnNode drawBuffer,
                MethodNode rebuild, MethodNode compiledResult, MethodNode queueUpload,
                MethodInsnNode upload, MethodInsnNode vbosEnabled) {
            this.chunk = chunk;
            this.task = task;
            this.compiled = compiled;
            this.vertexBuffer = vertexBuffer;
            this.dispatcher = dispatcher;
            this.vboList = vboList;
            this.displayList = displayList;
            this.draw = draw;
            this.drawBuffer = drawBuffer;
            this.rebuild = rebuild;
            this.compiledResult = compiledResult;
            this.queueUpload = queueUpload;
            this.upload = upload;
            this.vbosEnabled = vbosEnabled;
        }
    }

    private final String version;
    private final AtlasClasses atlas;
    private final QuadClasses quad;
    private final MeshClasses mesh;
    private final DisplayListClasses lists;

    LegacyAtlasPatch(String version, AtlasClasses atlas, QuadClasses quad, MeshClasses mesh) {
        this(version, atlas, quad, mesh, null);
    }

    LegacyAtlasPatch(String version, AtlasClasses atlas, DisplayListClasses lists) {
        this(version, atlas, null, null, lists);
    }

    private LegacyAtlasPatch(String version, AtlasClasses atlas, QuadClasses quad, MeshClasses mesh,
            DisplayListClasses lists) {
        this.version = version;
        this.atlas = atlas;
        this.quad = quad;
        this.mesh = mesh;
        this.lists = lists;
    }

    static Map<String, byte[]> prepare(Path client, String expectedSha1, ClassLoader loader) throws Exception {
        if (!AtlasAgent.matchesClientSha1(client, expectedSha1)) return Collections.emptyMap();
        return LegacyAtlasLayout.resolve(client, new LegacyClientClasses(client)).patchClasses(client, loader);
    }

    Map<String, byte[]> patchClasses(Path client, ClassLoader loader) throws IOException {
        Map<String, Integer> hooks = hooks();
        return AtlasAgent.patchClasses(client, loader, hooks.keySet(),
                (name, bytes) -> transform(name, bytes, hooks.get(name)));
    }

    Map<String, byte[]> patchClasses(LegacyClientClasses classes) {
        Map<String, byte[]> patched = new HashMap<>();
        hooks().forEach((name, count) -> patched.put(name, transform(name, classes.code(name), count)));
        return patched;
    }

    private Map<String, Integer> hooks() {
        Map<String, Integer> hooks = new HashMap<>();
        hooks.put(atlas.map, 3);
        hooks.put(atlas.sprite, atlas.uv.size() + (atlas.interpolation == null ? 1 : 2));
        if (lists != null) {
            lists.deletes.forEach((owner, count) -> hooks.merge(owner, count, Integer::sum));
            hooks.merge(lists.chunk, 3, Integer::sum);
            hooks.merge(lists.batches, 1, Integer::sum);
        } else {
            hooks.put(quad.baked, 1);
            hooks.put(quad.retextured, 0);
            if (quad.faceBakery != null) hooks.put(quad.faceBakery, 1);
            hooks.put(mesh.chunk, 1);
            hooks.put(mesh.compiled, 0);
            hooks.put(mesh.vertexBuffer, 0);
            hooks.put(mesh.dispatcher, 1);
            hooks.put(mesh.vboList, 1);
            hooks.put(mesh.displayList, 1);
        }
        return hooks;
    }

    private byte[] transform(String owner, byte[] original, int expected) {
        ClassReader reader = new ClassReader(original);
        boolean splitInterpolation = atlas.sprite.equals(owner) && atlas.interpolation != null;
        ClassWriter writer = new ClassWriter(reader, splitInterpolation ? ClassWriter.COMPUTE_FRAMES : ClassWriter.COMPUTE_MAXS);
        String bridge = null;
        if (atlas.map.equals(owner)) bridge = ATLAS;
        if (atlas.sprite.equals(owner)) bridge = splitInterpolation ? INTERPOLATED_SPRITE : SPRITE;
        if (mesh != null && (mesh.compiled.equals(owner) || mesh.vertexBuffer.equals(owner))) bridge = MESH;
        final String extraInterface = bridge;
        int[] hits = {0};
        reader.accept(new ClassVisitor(ASM9, writer) {
            @Override
            public void visit(int version, int access, String name, String type, String parent,
                    String[] interfaces) {
                if (extraInterface != null) {
                    int count = interfaces == null ? 0 : interfaces.length;
                    String[] extended = new String[count + 1];
                    if (count != 0) System.arraycopy(interfaces, 0, extended, 0, count);
                    extended[count] = extraInterface.substring(1, extraInterface.length() - 1);
                    interfaces = extended;
                }
                super.visit(version, access, name, type, parent, interfaces);
            }

            @Override
            public MethodVisitor visitMethod(int access, String name, String desc, String type,
                    String[] exceptions) {
                if (atlas.map.equals(owner)) {
                    boolean stitch = matches(atlas.stitch, name, desc);
                    boolean tick = matches(atlas.tick, name, desc);
                    if (stitch || tick) {
                        hits[0]++;
                        String originalName = stitch ? "bamboo$stitch" : "bamboo$tick";
                        atlasMethod(super.visitMethod(access, name, desc, type, exceptions),
                                originalName, desc, stitch);
                        return super.visitMethod(ACC_PRIVATE | ACC_SYNTHETIC, originalName,
                                desc, type, exceptions);
                    }
                }
                if (lists != null && lists.chunk.equals(owner) && matches(lists.rebuild, name, desc)) {
                    hits[0]++;
                    rebuildLists(super.visitMethod(access, name, desc, type, exceptions));
                    MethodVisitor body = super.visitMethod(ACC_PRIVATE | ACC_SYNTHETIC, "bamboo$rebuildLists",
                            desc, type, exceptions);
                    return listHooks(body, owner, true, false, hits);
                }
                if (mesh != null && mesh.chunk.equals(owner) && matches(mesh.rebuild, name, desc)) {
                    hits[0]++;
                    rebuildMesh(super.visitMethod(access, name, desc, type, exceptions));
                    return super.visitMethod(ACC_PRIVATE | ACC_SYNTHETIC, "bamboo$rebuildMesh",
                            desc, type, exceptions);
                }
                if (quad != null && owner.equals(quad.faceBakery) && matches(quad.bake, name, desc)) {
                    hits[0]++;
                    bakeQuad(super.visitMethod(access, name, desc, type, exceptions), desc);
                    return super.visitMethod(ACC_PRIVATE | ACC_SYNTHETIC, "bamboo$bake", desc, type, exceptions);
                }
                MethodVisitor method = super.visitMethod(access, name, desc, type, exceptions);
                if (atlas.map.equals(owner) && matches(atlas.reload, name, desc)) {
                    return entry(method, hits, LegacyAtlasPatch::invalidate);
                }
                if (atlas.sprite.equals(owner)) {
                    if (splitInterpolation && matches(atlas.interpolation, name, desc)) {
                        return interpolationHook(cv, method, access, name, desc, type, exceptions, hits);
                    }
                    return spriteHooks(name, desc, method, hits);
                }
                if (lists != null) {
                    return listHooks(method, owner, false,
                            lists.batches.equals(owner) && matches(lists.draw, name, desc), hits);
                }
                if (quad.baked.equals(owner) && matches(quad.vertexData, name, desc)) {
                    return entry(method, hits, out -> {
                        out.visitVarInsn(ALOAD, 0);
                        out.visitMethodInsn(INVOKEVIRTUAL, quad.baked, QUAD_SPRITE, "()" + ref(atlas.sprite), false);
                        runtime(out, "useSprite", "(" + SPRITE + ")V");
                    });
                }
                if (mesh.vboList.equals(owner) && matches(mesh.draw, name, desc)) {
                    return new MethodVisitor(ASM9, method) {
                        @Override
                        public void visitMethodInsn(int op, String target, String called, String sig, boolean itf) {
                            if (matches(mesh.drawBuffer, op, target, called, sig)) {
                                // Keep the original buffer and draw mode on the operand stack.
                                super.visitInsn(DUP2);
                                super.visitInsn(POP);
                                runtime(mv, "drawMesh", "(" + MESH + ")V");
                                hits[0]++;
                            }
                            super.visitMethodInsn(op, target, called, sig, itf);
                        }
                    };
                }
                if (mesh.displayList.equals(owner) && matches(mesh.draw, name, desc)) {
                    return entry(method, hits, out -> runtime(out, "useUnknownMesh", "()V"));
                }
                if (mesh.dispatcher.equals(owner) && matches(mesh.queueUpload, name, desc)) {
                    return new MethodVisitor(ASM9, method) {
                        @Override
                        public void visitMethodInsn(int op, String target, String called, String sig, boolean itf) {
                            if (matches(mesh.upload, op, target, called, sig)) {
                                super.visitInsn(DUP);
                                super.visitVarInsn(ALOAD, 4);
                                runtime(mv, "copyUsage", "(" + MESH + MESH + ")V");
                                hits[0]++;
                            }
                            super.visitMethodInsn(op, target, called, sig, itf);
                        }
                    };
                }
                return method;
            }

            @Override
            public void visitEnd() {
                if (atlas.map.equals(owner)) atlasBridge(cv);
                if (atlas.sprite.equals(owner)) {
                    fieldBridge(cv, owner, "bambooSpriteState", STATE);
                    spriteUpload(cv);
                }
                if (mesh != null && (mesh.compiled.equals(owner) || mesh.vertexBuffer.equals(owner))) {
                    fieldBridge(cv, owner, "bambooAtlasUsage", USAGE);
                }
                if (quad != null && quad.baked.equals(owner) && quad.faceBakery != null) {
                    fieldBridge(cv, owner, QUAD_SPRITE, ref(atlas.sprite));
                } else if (quad != null && (quad.baked.equals(owner) || quad.retextured.equals(owner))) {
                    String field = quad.baked.equals(owner) ? quad.spriteField : quad.replacementField;
                    fieldGetter(cv, owner, QUAD_SPRITE, field, ref(atlas.sprite));
                }
                super.visitEnd();
            }
        }, splitInterpolation ? ClassReader.SKIP_FRAMES : 0);
        if (hits[0] != expected) throw new IllegalStateException("unexpected atlas hooks in " + owner);
        return writer.toByteArray();
    }

    private static void invalidate(MethodVisitor out) {
        out.visitVarInsn(ALOAD, 0);
        runtime(out, "invalidate", "(" + ATLAS + ")V");
    }

    private void atlasMethod(MethodVisitor out, String original, String desc, boolean stitch) {
        out.visitCode();
        if (stitch) {
            invalidate(out);
        } else {
            out.visitVarInsn(ALOAD, 0);
            if (atlas.vbosEnabled == null) out.visitInsn(ICONST_1);
            else invoke(out, atlas.vbosEnabled);
            runtime(out, "beginTick", "(" + ATLAS + "Z)V");
        }
        out.visitVarInsn(ALOAD, 0);
        int local = 1;
        for (Type argument : Type.getArgumentTypes(desc)) {
            out.visitVarInsn(argument.getOpcode(ILOAD), local);
            local += argument.getSize();
        }
        out.visitMethodInsn(INVOKESPECIAL, atlas.map, original, desc, false);
        Label done = null;
        if (stitch && atlas.blockType != null) {
            done = new Label();
            out.visitVarInsn(ALOAD, 0);
            out.visitFieldInsn(GETFIELD, atlas.map, atlas.blockType, "I");
            out.visitJumpInsn(IFNE, done);
        }
        out.visitVarInsn(ALOAD, 0);
        if (stitch) {
            out.visitVarInsn(ALOAD, 0);
            out.visitFieldInsn(GETFIELD, atlas.map, atlas.animations, "Ljava/util/List;");
            out.visitLdcInsn(version);
            runtime(out, "rebuild", "(" + ATLAS + "Ljava/util/List;Ljava/lang/String;)V");
        } else {
            runtime(out, "endTick", "(" + ATLAS + ")V");
        }
        if (done != null) {
            out.visitLabel(done);
            out.visitFrame(F_SAME, 0, null, 0, null);
        }
        finish(out, RETURN);
    }

    private MethodVisitor spriteHooks(String name, String desc, MethodVisitor method, int[] hits) {
        if (atlas.uv.stream().anyMatch(m -> matches(m, name, desc))) {
            return entry(method, hits, out -> {
                out.visitVarInsn(ALOAD, 0);
                out.visitFieldInsn(GETFIELD, atlas.sprite, "bambooSpriteState", STATE);
                runtime(out, "use", "(" + STATE + ")V");
            });
        }
        if (!matches(atlas.keyframe, name, desc)) return method;
        return new MethodVisitor(ASM9, method) {
            @Override
            public void visitMethodInsn(int op, String target, String called, String sig, boolean itf) {
                if (matches(atlas.upload, op, target, called, sig)) {
                    super.visitVarInsn(ALOAD, 0);
                    super.visitFieldInsn(GETFIELD, atlas.sprite, "bambooSpriteState", STATE);
                    super.visitMethodInsn(INVOKESTATIC, atlas.sprite, "bamboo$upload",
                            "(" + UPLOAD_ARGUMENTS + STATE + ")V", false);
                    hits[0]++;
                } else {
                    super.visitMethodInsn(op, target, called, sig, itf);
                }
            }
        };
    }

    private MethodVisitor interpolationHook(ClassVisitor output, MethodVisitor original, int access,
            String name, String desc, String type, String[] exceptions, int[] hits) {
        return new MethodNode(ASM9, access, name, desc, type, exceptions) {
            @Override
            public void visitEnd() {
                MethodNode pixels = splitInterpolation(this);
                accept(original);
                pixels.accept(output);
                hits[0]++;
            }
        };
    }

    private MethodNode splitInterpolation(MethodNode method) {
        // The vanilla prefix validates the frame indices and loads both mip sources.
        // Give the pixel loop those sources and the weight without the three index locals.
        List<MethodInsnNode> reads = LegacyAtlasLayout.calls(method, call -> call.owner.equals("java/util/List")
                && call.name.equals("get") && call.desc.equals("(I)Ljava/lang/Object;"));
        List<MethodInsnNode> uploads = LegacyAtlasLayout.calls(method, call -> LegacyAtlasLayout.sameCall(atlas.upload, call));
        if (reads.size() != 2 || uploads.size() != 1 || !method.tryCatchBlocks.isEmpty()) {
            throw new IllegalStateException("unexpected legacy sprite interpolation body");
        }
        final int firstMipLocal = 6;
        final int secondMipLocal = 7;
        frameSourceStore(reads.get(0), firstMipLocal);
        AbstractInsnNode nextSource = frameSourceStore(reads.get(1), secondMipLocal);
        AbstractInsnNode upload = uploads.get(0);
        int firstPixel = method.instructions.indexOf(nextSource) + 1;
        int lastPixel = method.instructions.indexOf(upload);
        AbstractInsnNode exit = method.instructions.getLast();
        while (exit != null && exit.getOpcode() < 0) exit = exit.getPrevious();
        if (firstPixel > lastPixel || exit == null || exit.getOpcode() != RETURN
                || LegacyAtlasLayout.previousOpcode(exit) != upload) {
            throw new IllegalStateException("unexpected legacy sprite interpolation exit");
        }
        AbstractInsnNode[] code = method.instructions.toArray();
        for (int i = 0; i < code.length; i++) {
            AbstractInsnNode insn = code[i];
            if (insn instanceof JumpInsnNode) {
                int target = method.instructions.indexOf(((JumpInsnNode) insn).label);
                if ((i >= firstPixel && i <= lastPixel) != (target >= firstPixel && target <= lastPixel)) {
                    throw new IllegalStateException("branch crosses legacy sprite interpolation boundary");
                }
            } else if (insn.getOpcode() == LOOKUPSWITCH || insn.getOpcode() == TABLESWITCH) {
                throw new IllegalStateException("unexpected switch in legacy sprite interpolation");
            }
        }

        MethodNode pixels = new MethodNode(ASM9, ACC_PUBLIC | ACC_FINAL | ACC_SYNTHETIC,
                "bambooInterpolate", "(" + INTERPOLATION_INPUTS + ")V", null, null);
        for (int i = firstPixel; i <= lastPixel; i++) {
            AbstractInsnNode insn = code[i];
            if (insn instanceof VarInsnNode) {
                VarInsnNode local = (VarInsnNode) insn;
                local.var = interpolationLocal(local.var);
            } else if (insn instanceof IincInsnNode) {
                IincInsnNode local = (IincInsnNode) insn;
                local.var = interpolationLocal(local.var);
            }
            method.instructions.remove(insn);
            pixels.instructions.add(insn);
        }
        pixels.instructions.add(new InsnNode(RETURN));
        method.localVariables.clear();
        MethodNode beforePixels = new MethodNode();
        beforePixels.visitVarInsn(ALOAD, 0);
        beforePixels.visitVarInsn(DLOAD, 1);
        beforePixels.visitVarInsn(ALOAD, firstMipLocal);
        beforePixels.visitVarInsn(ALOAD, secondMipLocal);
        runtime(beforePixels, "interpolate", "(" + INTERPOLATED_SPRITE + INTERPOLATION_INPUTS + ")V");
        method.instructions.insert(nextSource, beforePixels.instructions);
        return pixels;
    }

    private static AbstractInsnNode frameSourceStore(MethodInsnNode read, int slot) {
        AbstractInsnNode cast = read.getNext();
        AbstractInsnNode store = cast.getNext();
        if (cast.getOpcode() != CHECKCAST || !((TypeInsnNode) cast).desc.equals("[[I")
                || store.getOpcode() != ASTORE || ((VarInsnNode) store).var != slot) {
            throw new IllegalStateException("unexpected legacy sprite interpolation frame source");
        }
        return store;
    }

    private static int interpolationLocal(int slot) {
        if (slot < 3) return slot;
        if (slot >= 6) return slot - 3;
        throw new IllegalStateException("legacy sprite interpolation uses a frame index in its pixel loop");
    }

    private void atlasBridge(ClassVisitor output) {
        bridgeMethod(output, "bambooTexture", "()I", IRETURN, out -> {
            out.visitVarInsn(ALOAD, 0);
            invoke(out, atlas.texture);
        });
        bridgeMethod(output, "bambooBoundTexture", "()I", IRETURN, out -> {
            out.visitLdcInsn(0x8069); // GL_TEXTURE_BINDING_2D
            out.visitMethodInsn(INVOKESTATIC, "org/lwjgl/opengl/GL11", "glGetInteger", "(I)I", false);
        });
        bridgeMethod(output, "bambooBindTexture", "(I)V", RETURN, out -> {
            out.visitVarInsn(ILOAD, 1);
            invoke(out, atlas.bind);
        });
        bridgeMethod(output, "bambooUpload", UPLOAD, RETURN, out -> vanillaUpload(out, 1));
    }

    private void spriteUpload(ClassVisitor output) {
        MethodVisitor out = output.visitMethod(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC,
                "bamboo$upload", "(" + UPLOAD_ARGUMENTS + STATE + ")V", null, null);
        out.visitCode();
        out.visitVarInsn(ALOAD, 7);
        uploadArguments(out, 0);
        runtime(out, "defer", "(" + STATE + UPLOAD_ARGUMENTS + ")Z");
        Label deferred = new Label();
        out.visitJumpInsn(IFNE, deferred);
        vanillaUpload(out, 0);
        out.visitLabel(deferred);
        out.visitFrame(F_SAME, 0, null, 0, null);
        finish(out, RETURN);
    }

    private static void uploadArguments(MethodVisitor out, int base) {
        out.visitVarInsn(ALOAD, base);
        for (int i = 1; i <= 6; i++) out.visitVarInsn(ILOAD, base + i);
    }

    private void vanillaUpload(MethodVisitor out, int base) {
        uploadArguments(out, base);
        invoke(out, atlas.upload);
    }

    private void rebuildMesh(MethodVisitor out) {
        out.visitCode();
        Label start = new Label(), end = new Label(), failure = new Label();
        out.visitTryCatchBlock(start, end, failure, null);
        runtime(out, "beginMesh", "()V");
        out.visitLabel(start);
        out.visitVarInsn(ALOAD, 0);
        for (int i = 1; i <= 3; i++) out.visitVarInsn(FLOAD, i);
        out.visitVarInsn(ALOAD, 4);
        out.visitMethodInsn(INVOKESPECIAL, mesh.chunk, "bamboo$rebuildMesh", mesh.rebuild.desc, false);
        out.visitVarInsn(ALOAD, 4);
        out.visitMethodInsn(INVOKEVIRTUAL, mesh.task, mesh.compiledResult.name, mesh.compiledResult.desc, false);
        runtime(out, "finishMesh", "(" + MESH + ")V");
        out.visitLabel(end);
        out.visitInsn(RETURN);
        out.visitLabel(failure);
        out.visitFrame(F_SAME1, 0, null, 1, new Object[] {"java/lang/Throwable"});
        runtime(out, "abortMesh", "()V");
        finish(out, ATHROW);
    }

    private void rebuildLists(MethodVisitor out) {
        out.visitCode();
        Label start = new Label(), end = new Label(), failure = new Label();
        out.visitTryCatchBlock(start, end, failure, null);
        out.visitLabel(start);
        out.visitVarInsn(ALOAD, 0);
        out.visitVarInsn(ALOAD, 1);
        out.visitMethodInsn(INVOKESPECIAL, lists.chunk, "bamboo$rebuildLists", lists.rebuild.desc, false);
        out.visitLabel(end);
        runtime(out, "abortMesh", "()V");
        out.visitInsn(RETURN);
        out.visitLabel(failure);
        out.visitFrame(F_SAME1, 0, null, 1, new Object[] {"java/lang/Throwable"});
        runtime(out, "abortMesh", "()V");
        finish(out, ATHROW);
    }

    private MethodVisitor listHooks(MethodVisitor method, String owner, boolean rebuild, boolean draw, int[] hits) {
        boolean deletes = lists.deletes.containsKey(owner);
        if (!rebuild && !draw && !deletes) return method;
        return new MethodVisitor(ASM9, method) {
            @Override
            public void visitMethodInsn(int op, String target, String name, String desc, boolean itf) {
                if (rebuild && target.equals(lists.chunk) && matches(lists.begin, name, desc)) {
                    // The original call receives (this, layer). Record the corresponding list name.
                    super.visitInsn(DUP2);
                    super.visitInsn(SWAP);
                    super.visitFieldInsn(GETFIELD, lists.chunk, lists.listBase, "I");
                    super.visitInsn(IADD);
                    runtime(mv, "beginDisplayList", "(I)V");
                    hits[0]++;
                } else if (draw && op == INVOKESTATIC && target.equals("org/lwjgl/opengl/GL11")
                        && name.equals("glCallLists") && desc.equals("(Ljava/nio/IntBuffer;)V")) {
                    super.visitInsn(DUP);
                    runtime(mv, "drawDisplayLists", "(Ljava/nio/IntBuffer;)V");
                    hits[0]++;
                } else if (deletes && op == INVOKESTATIC && target.equals("org/lwjgl/opengl/GL11")
                        && name.equals("glDeleteLists") && desc.equals("(II)V")) {
                    super.visitInsn(DUP2);
                    runtime(mv, "deleteDisplayLists", "(II)V");
                    hits[0]++;
                }
                super.visitMethodInsn(op, target, name, desc, itf);
                if (rebuild && target.equals(lists.chunk) && matches(lists.end, name, desc)) {
                    runtime(mv, "finishDisplayList", "()V");
                    hits[0]++;
                }
            }
        };
    }

    private void bakeQuad(MethodVisitor out, String desc) {
        out.visitCode();
        out.visitVarInsn(ALOAD, 0);
        int local = 1;
        int sprite = 0;
        for (Type argument : Type.getArgumentTypes(desc)) {
            out.visitVarInsn(argument.getOpcode(ILOAD), local);
            if (argument.getDescriptor().equals(ref(atlas.sprite))) sprite = local;
            local += argument.getSize();
        }
        out.visitMethodInsn(INVOKESPECIAL, quad.faceBakery, "bamboo$bake", desc, false);
        out.visitInsn(DUP);
        out.visitVarInsn(ALOAD, sprite);
        out.visitMethodInsn(INVOKEVIRTUAL, quad.baked, QUAD_SPRITE, "(" + ref(atlas.sprite) + ")V", false);
        finish(out, ARETURN);
    }

    private static MethodVisitor entry(MethodVisitor method, int[] hits, Consumer<MethodVisitor> hook) {
        return new MethodVisitor(ASM9, method) {
            @Override
            public void visitCode() {
                super.visitCode();
                hook.accept(mv);
                hits[0]++;
            }
        };
    }

    private static void fieldBridge(ClassVisitor output, String owner, String field, String desc) {
        output.visitField(ACC_PRIVATE | ACC_SYNTHETIC, field, desc, null, null).visitEnd();
        fieldGetter(output, owner, field, field, desc);
        bridgeMethod(output, field, "(" + desc + ")V", RETURN, out -> {
            out.visitVarInsn(ALOAD, 0);
            out.visitVarInsn(ALOAD, 1);
            out.visitFieldInsn(PUTFIELD, owner, field, desc);
        });
    }

    private static void fieldGetter(ClassVisitor output, String owner, String method, String field, String desc) {
        bridgeMethod(output, method, "()" + desc, ARETURN, out -> {
            out.visitVarInsn(ALOAD, 0);
            out.visitFieldInsn(GETFIELD, owner, field, desc);
        });
    }

    private static String ref(String type) {
        return "L" + type + ";";
    }

    private static boolean matches(MethodNode method, String name, String desc) {
        return method.name.equals(name) && method.desc.equals(desc);
    }

    private static boolean matches(MethodInsnNode call, int opcode, String owner, String name, String desc) {
        return call.getOpcode() == opcode && call.owner.equals(owner) && call.name.equals(name) && call.desc.equals(desc);
    }

    private static void invoke(MethodVisitor out, MethodInsnNode call) {
        out.visitMethodInsn(call.getOpcode(), call.owner, call.name, call.desc, call.itf);
    }

    private static void bridgeMethod(ClassVisitor output, String name, String desc,
            int result, Consumer<MethodVisitor> body) {
        MethodVisitor method = output.visitMethod(ACC_PUBLIC | ACC_SYNTHETIC, name, desc, null, null);
        method.visitCode();
        body.accept(method);
        finish(method, result);
    }

    private static void runtime(MethodVisitor out, String name, String desc) {
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, name, desc, false);
    }

    private static void finish(MethodVisitor out, int result) {
        out.visitInsn(result);
        out.visitMaxs(0, 0);
        out.visitEnd();
    }
}
