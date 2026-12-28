-- Small registration API. Nothing here opens files, loads modules or calls a game.
local function noop() end
local function identity(v) return v end
local function vec(x,y,z) return { x=x, y=y, z=z } end
local function convar()
    return {GetInt=function() return 1 end, GetFloat=function() return 1 end, GetBool=function() return true end}
end
function AddCSLuaFile() end
function include() end -- Each source is scheduled independently by the host.
function DEFINE_BASECLASS(name) ENT.Base=name end
function PrecacheParticleSystem() end
function Sound(s) return s end
CreateConVar,GetConVar,CreateClientConVar=convar,convar,convar
Vector,Angle,Color=vec,vec,vec
Material=identity
CLIENT=false
SERVER=true
SWEP={Primary={},Secondary={},Animations={},Attachments={},IronSightsPos={},VElements={},WElements={}}
ENT={}
ATTACHMENT={}
ACT_VM_RELOAD,ACT_VM_PRIMARYATTACK,ACT_VM_SECONDARYATTACK=1,2,3
ACT_SHOTGUN_PUMP,ACT_SHOTGUN_RELOAD_START,ACT_VM_DEPLOY,ACT_VM_UNDEPLOY=4,5,6,7
MAT_DIRT,MAT_FLESH,MAT_DEFAULT,MAT_WOOD,MAT_ALIENFLESH,MAT_BLOODYFLESH=1,2,3,4,5,6
function TFAUpdateAttachments() end
function CurTime() return 0 end
UnPredictedCurTime=CurTime
function istable(x) return type(x)=="table" end
weapons={GetStored=noop,Get=noop,Register=noop}
TFA={AttachmentColors={},Enum={},AddSound=noop,AddWeaponSound=noop,UpdateAttachments=noop,AddFireSound=noop}
list={Set=noop}
hook={Add=noop,Remove=noop}
net={Receive=noop}
surface={GetTextureID=identity}
game={AddParticles=noop,AddAmmoType=noop}
util={AddNetworkString=noop,PrecacheModel=noop}
player_manager={
    AddValidModel=function(name,path) modelName=name modelPath=path end,
    AddValidHands=function(name,path,skin,body) handsPath=path end
}
sounds={}
sound={Add=function(t)
    if t and t.name then
        local path=t.sound
        if type(path)=="table" then path=path[1] end
        sounds[t.name]=path
    end
end}
